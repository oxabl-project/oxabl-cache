//! The billing rules on the cache server: what the organization's billing state asks of its
//! tenant, and the calls that bring the tenant there.
//!
//! - The tenant has the limits of the organization's plan; after an ended subscription's paid
//!   period, of the default plan.
//! - The tenant is suspended when the grace of a failed payment has passed, or when an ended
//!   subscription's paid period is over (unless the default plan is a free tier). Then the
//!   organization lapses: `delete_after` is 31 days after the later of the suspension and the end
//!   of the paid period, and the teardown sweep deletes it then (`crate::hosted::teardown`).
//! - A tenant the app suspended for billing is resumed when neither holds any longer: a payment
//!   after the failure, or a new subscription.
//!
//! [`reconcile`] runs after each Stripe event (the job `billing.reconcile`) and each day for every
//! organization (`billing:enforce`), so a grace that ran out, a paid period that ended, a failed
//! call or a changed plan in the configuration is caught within a day. It only calls the server
//! when the tenant differs from what the app last set, and leaves alone what an operator's override
//! holds (`super::overrides`).

use laravel::model::update;
use laravel::queue::{Queueable, job};
use laravel::time::Timestamp;
use serde_json::json;

use super::events::{falls_back_to_free, is_ended, lapse_until};
use super::overrides;
use crate::cache::{AdminClient, Provisioning, TenantId};
use crate::config::billing::{Billing, Plan};
use crate::models::{AuditAction, AuditEntry, Organization, OrganizationStatus};

/// Why billing suspends a tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suspension {
    /// The grace of a failed payment has passed.
    Unpaid,
    /// The subscription ended and its paid period is over.
    Ended,
}

impl Suspension {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unpaid => "unpaid",
            Self::Ended => "ended",
        }
    }
}

/// What one reconciliation did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciled {
    /// The tenant was as billing asks, or the organization has none to set.
    Nothing,
    Changed,
    /// The server refused or failed; nothing is marked done, so the next run tries again.
    Failed,
}

/// Whether an organization's subscription ended and its paid period is over.
pub fn subscription_over(organization: &Organization, now: Timestamp) -> bool {
    organization.subscription_status.as_deref().is_some_and(is_ended)
        && organization.paid_until.is_none_or(|paid| paid <= now)
}

/// The plan whose limits the tenant has now.
pub fn effective_plan<'a>(billing: &'a Billing, organization: &Organization, now: Timestamp) -> Option<&'a Plan> {
    if subscription_over(organization, now) {
        return billing.plans.as_ref().map(|plans| plans.default_plan());
    }

    billing.plan_of(organization.plan.as_deref())
}

/// Whether billing suspends the organization's tenant now, and why.
pub fn suspension(billing: &Billing, organization: &Organization, now: Timestamp) -> Option<Suspension> {
    if subscription_over(organization, now) && !falls_back_to_free(billing) {
        return Some(Suspension::Ended);
    }
    if organization.grace_ends_at.is_some_and(|end| end <= now) {
        return Some(Suspension::Unpaid);
    }

    None
}

/// Brings the tenant of the organization `id` to what billing asks. An organization that is
/// being deleted, or has no tenant, is left alone.
pub async fn reconcile(admin: &AdminClient, id: i64) -> laravel::Result<Reconciled> {
    let Some(organization) = Organization::find(id).await? else {
        return Ok(Reconciled::Nothing);
    };
    let tenant = organization
        .tenant_id
        .as_deref()
        .and_then(|tenant| tenant.parse::<TenantId>().ok());
    let Some(tenant) = tenant.filter(|_| !organization.is_deleting()) else {
        return Ok(Reconciled::Nothing);
    };
    let billing = laravel::config().section::<Billing>().clone();
    let now = Timestamp::from(laravel::now());

    let held = overrides::standing(&billing, &organization, now).await?;
    let limits = match held.limits {
        true => Reconciled::Nothing,
        false => set_limits(admin, &billing, &organization, &tenant, now).await?,
    };
    let status = match held.status {
        true => Reconciled::Nothing,
        false => set_status(admin, &billing, &organization, &tenant, now).await?,
    };

    Ok(match (limits, status) {
        (Reconciled::Failed, _) | (_, Reconciled::Failed) => Reconciled::Failed,
        (Reconciled::Changed, _) | (_, Reconciled::Changed) => Reconciled::Changed,
        _ => Reconciled::Nothing,
    })
}

async fn set_limits(
    admin: &AdminClient,
    billing: &Billing,
    organization: &Organization,
    tenant: &TenantId,
    now: Timestamp,
) -> laravel::Result<Reconciled> {
    let Some(plan) = effective_plan(billing, organization, now) else {
        return Ok(Reconciled::Nothing);
    };
    let wanted = serde_json::to_string(&plan.limits)?;
    if organization.tenant_limits.as_deref() == Some(wanted.as_str()) {
        return Ok(Reconciled::Nothing);
    }
    if let Err(error) = admin.set_quota(tenant, &plan.limits).await {
        tracing::warn!(%error, organization = %organization.public_id, "the cache server did not set the plan's limits");
        return Ok(Reconciled::Failed);
    }
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        tenant_limits: Some(wanted),
        updated_at: laravel::now(),
    })
    .await?;
    AuditEntry::record(
        organization.id,
        None,
        AuditAction::QuotaSet,
        &organization.name,
        json!({ "plan": plan.name, "hard_bytes": plan.limits.hard_bytes, "egress_bytes": plan.limits.egress_bytes }),
    )
    .await?;

    Ok(Reconciled::Changed)
}

async fn set_status(
    admin: &AdminClient,
    billing: &Billing,
    organization: &Organization,
    tenant: &TenantId,
    now: Timestamp,
) -> laravel::Result<Reconciled> {
    match (
        suspension(billing, organization, now),
        organization.billing_suspended_at,
    ) {
        (Some(why), None) => suspend(admin, organization, tenant, why).await,
        (Some(Suspension::Ended), Some(suspended)) if organization.status == OrganizationStatus::Active => {
            lapse(organization, suspended).await?;
            Ok(Reconciled::Changed)
        }
        (None, Some(_)) => resume(admin, organization, tenant).await,
        _ => Ok(Reconciled::Nothing),
    }
}

async fn suspend(
    admin: &AdminClient,
    organization: &Organization,
    tenant: &TenantId,
    why: Suspension,
) -> laravel::Result<Reconciled> {
    let suspended = match admin.suspend_tenant(tenant).await {
        Ok(suspended) => suspended,
        Err(error) => {
            tracing::warn!(%error, organization = %organization.public_id, "the cache server did not suspend the tenant for billing");
            return Ok(Reconciled::Failed);
        }
    };
    let Some(at) = suspended
        .suspended_at
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
    else {
        tracing::warn!(organization = %organization.public_id, "the suspended tenant has no suspended_at");
        return Ok(Reconciled::Failed);
    };
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        billing_suspended_at: Some(at),
        updated_at: laravel::now(),
    })
    .await?;
    AuditEntry::record(
        organization.id,
        None,
        AuditAction::BillingSuspended,
        &organization.name,
        json!({ "tenant": organization.tenant_id, "reason": why.name() }),
    )
    .await?;
    if why == Suspension::Ended {
        lapse(organization, at).await?;
    }

    Ok(Reconciled::Changed)
}

/// The organization lapses: the teardown sweep deletes it at `delete_after` unless a new
/// subscription starts first.
async fn lapse(organization: &Organization, suspended_at: Timestamp) -> laravel::Result<()> {
    let delete_after = lapse_until(suspended_at, organization.paid_until);
    let lapsed = update!(Organization::query()
        .filter(Organization::id.eq(organization.id))
        .filter(Organization::status.eq(OrganizationStatus::Active)) {
        status: OrganizationStatus::Lapsed,
        delete_after: Some(delete_after),
        updated_at: laravel::now(),
    })
    .await?;
    if lapsed == 1 {
        AuditEntry::record(
            organization.id,
            None,
            AuditAction::Lapsed,
            &organization.name,
            json!({ "tenant": organization.tenant_id, "delete_after": delete_after.as_second() }),
        )
        .await?;
    }

    Ok(())
}

async fn resume(admin: &AdminClient, organization: &Organization, tenant: &TenantId) -> laravel::Result<Reconciled> {
    if let Err(error) = admin.resume_tenant(tenant).await {
        tracing::warn!(%error, organization = %organization.public_id, "the cache server did not resume the tenant");
        return Ok(Reconciled::Failed);
    }
    let lapsed = organization.is_lapsed();
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        billing_suspended_at: None::<Timestamp>,
        status: if lapsed { OrganizationStatus::Active } else { organization.status },
        delete_after: if lapsed { None } else { organization.delete_after },
        updated_at: laravel::now(),
    })
    .await?;
    AuditEntry::record(
        organization.id,
        None,
        AuditAction::BillingResumed,
        &organization.name,
        json!({ "tenant": organization.tenant_id }),
    )
    .await?;

    Ok(Reconciled::Changed)
}

/// Reconciles one organization after a Stripe event changed it. A failed call is tried again
/// with backoff; the daily run catches what the tries do not.
#[derive(Queueable)]
pub struct ReconcileBilling {
    pub organization: i64,
}

#[job(name = "billing.reconcile", tries = 5, backoff = [10.seconds(), 1.minutes(), 5.minutes()])]
impl ReconcileBilling {
    async fn handle(self) -> laravel::Result<()> {
        let provisioning = laravel::container::resolve::<Provisioning>().await?;
        let Some(admin) = provisioning.client() else {
            tracing::warn!("billing changed an organization, and the app has no operator token to set its tenant");
            return Ok(());
        };
        match reconcile(admin, self.organization).await? {
            Reconciled::Failed => Err(laravel::Error::msg(
                "the cache server did not take the organization's billing state; the job tries again",
            )),
            _ => Ok(()),
        }
    }
}

/// What one daily run did.
#[derive(Debug, Default)]
pub struct Enforced {
    pub changed: usize,
    pub failed: usize,
}

/// Reconciles every organization with a tenant that is not being deleted.
pub async fn enforce(admin: &AdminClient) -> laravel::Result<Enforced> {
    let organizations = Organization::query()
        .filter(Organization::tenant_id.is_not_null())
        .filter(Organization::status.is_in([OrganizationStatus::Active, OrganizationStatus::Lapsed]))
        .order_by(Organization::id.asc())
        .get()
        .await?;
    let mut enforced = Enforced::default();
    for organization in organizations {
        match reconcile(admin, organization.id).await? {
            Reconciled::Changed => enforced.changed += 1,
            Reconciled::Failed => enforced.failed += 1,
            Reconciled::Nothing => {}
        }
    }

    Ok(enforced)
}
