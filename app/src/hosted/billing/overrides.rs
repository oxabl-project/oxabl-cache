//! The operator's word over billing. An operator who resumes a tenant that billing suspended (or
//! would suspend now), suspends a tenant, or sets the limits of a tenant whose limits billing sets,
//! records an override on the organization: who, when and why. While it stands, the billing rules
//! leave that part of the tenant alone.
//!
//! The rule, for each kind:
//!
//! - **Status, after a resume.** The override keeps billing's state at that time (its `basis`):
//!   `unpaid:<end of the grace>` or `ended:<end of the paid period>`. It ends as soon as billing
//!   asks something else: a payment ends the grace (billing then asks `active`), a new failed
//!   payment starts another grace, a new subscription, or an ended one whose paid period is over.
//!   Billing then applies its rules again, from where its state is.
//! - **Status, after a suspension.** No basis: billing never resumes a tenant an operator
//!   suspended. It ends only when an operator resumes the tenant or clears the override.
//! - **Limits.** The basis is the plan whose limits billing would set. It ends when the plan
//!   changes: a new subscription, a plan change, or the fall back to the default plan after an
//!   ended subscription. A renewal of the same plan does not end it.
//!
//! Any override ends when an operator clears it on the console; billing then applies its rules
//! at once. Each end is written to the console audit, and to the organization's audit log.

use laravel::model::create;
use laravel::time::Timestamp;
use serde_json::json;

use super::rules::{Suspension, effective_plan, suspension};
use crate::config::billing::Billing;
use crate::models::{
    Actor, AuditAction, AuditEntry, BillingOverride, ConsoleAction, ConsoleAuditEntry, ConsoleRecord, Organization,
    OverrideKind,
};

/// Billing's state of the tenant's status: `active` when billing asks nothing, else why it
/// suspends and until when that holds.
pub fn status_basis(billing: &Billing, organization: &Organization, now: Timestamp) -> String {
    let seconds = |at: Option<Timestamp>| at.map_or(0, |at| at.as_second());
    match suspension(billing, organization, now) {
        None => "active".to_owned(),
        Some(Suspension::Unpaid) => format!("unpaid:{}", seconds(organization.grace_ends_at)),
        Some(Suspension::Ended) => format!("ended:{}", seconds(organization.paid_until)),
    }
}

/// Billing's state of the tenant's limits: the plan whose limits it sets, or `None` without plans.
pub fn limits_basis(billing: &Billing, organization: &Organization, now: Timestamp) -> Option<String> {
    effective_plan(billing, organization, now).map(|plan| plan.name.clone())
}

fn basis_now(kind: OverrideKind, billing: &Billing, organization: &Organization, now: Timestamp) -> Option<String> {
    match kind {
        OverrideKind::Status => Some(status_basis(billing, organization, now)),
        OverrideKind::Limits => limits_basis(billing, organization, now),
    }
}

/// The overrides of an organization, by kind.
pub async fn of(organization: &Organization) -> laravel::Result<Vec<BillingOverride>> {
    BillingOverride::query()
        .filter(BillingOverride::organization_id.eq(organization.id))
        .order_by(BillingOverride::id.asc())
        .get()
        .await
}

/// Which parts of the tenant an operator holds now. An override whose basis billing's state left
/// ends here, before the rules run, so billing applies them at once.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub status: bool,
    pub limits: bool,
}

pub async fn standing(billing: &Billing, organization: &Organization, now: Timestamp) -> laravel::Result<Standing> {
    let mut standing = Standing::default();
    for held in of(organization).await? {
        let Some(basis) = held.basis.as_deref() else {
            mark(&mut standing, held.kind);
            continue;
        };
        let current = basis_now(held.kind, billing, organization, now);
        if current.as_deref() == Some(basis) {
            mark(&mut standing, held.kind);
            continue;
        }
        end(
            organization,
            &held,
            &Actor::billing(),
            ConsoleAction::OverrideEnded,
            "billing's state changed",
        )
        .await?;
        tracing::info!(organization = %organization.public_id, kind = held.kind.name(), "billing's state changed, so an operator's override ended");
    }

    Ok(standing)
}

fn mark(standing: &mut Standing, kind: OverrideKind) {
    match kind {
        OverrideKind::Status => standing.status = true,
        OverrideKind::Limits => standing.limits = true,
    }
}

/// Puts an override of `kind` in place of any earlier one of that kind.
pub async fn hold(
    organization: &Organization,
    kind: OverrideKind,
    value: &str,
    basis: Option<String>,
    actor: &Actor,
    reason: &str,
) -> laravel::Result<()> {
    BillingOverride::query()
        .filter(BillingOverride::organization_id.eq(organization.id))
        .filter(BillingOverride::kind.eq(kind))
        .delete()
        .await?;
    create!(BillingOverride {
        organization_id: organization.id,
        kind: kind,
        value: value,
        basis: basis,
        actor_id: actor.id,
        actor: actor.name.as_str(),
        reason: reason,
        created_at: laravel::now(),
    })
    .await?;

    Ok(())
}

/// Ends the override of `kind`, when there is one, and says so in both audit logs. Returns
/// whether there was one.
pub async fn release(
    organization: &Organization,
    kind: OverrideKind,
    actor: &Actor,
    reason: &str,
) -> laravel::Result<bool> {
    let held = BillingOverride::query()
        .filter(BillingOverride::organization_id.eq(organization.id))
        .filter(BillingOverride::kind.eq(kind))
        .first()
        .await?;
    let Some(held) = held else {
        return Ok(false);
    };
    end(organization, &held, actor, ConsoleAction::OverrideCleared, reason).await?;

    Ok(true)
}

async fn end(
    organization: &Organization,
    held: &BillingOverride,
    actor: &Actor,
    action: ConsoleAction,
    reason: &str,
) -> laravel::Result<()> {
    let removed = BillingOverride::query()
        .filter(BillingOverride::id.eq(held.id))
        .delete()
        .await?;
    if removed == 0 {
        return Ok(());
    }
    ConsoleAuditEntry::record(ConsoleRecord {
        actor,
        action,
        tenant: organization.tenant_id.as_deref(),
        organization: Some(&organization.public_id),
        before: json!({ "override": held.kind.name(), "value": held.value, "basis": held.basis }),
        after: json!({ "override": null }),
        reason,
    })
    .await?;
    AuditEntry::record(
        organization.id,
        None,
        AuditAction::OverrideEnded,
        &organization.name,
        json!({ "override": held.kind.name(), "by": actor.name }),
    )
    .await
}
