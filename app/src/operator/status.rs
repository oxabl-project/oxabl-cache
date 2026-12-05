//! `POST /console/tenants/{tenant}/status` and `PUT /console/tenants/{tenant}/quota`: an operator
//! suspends or resumes a tenant, or sets its limits, always with a reason. Each action reads the
//! tenant first, so the console audit keeps what it was before and what the server answered after.
//!
//! Hosted, when an organization owns the tenant, the action is also the operator's word over
//! billing (`crate::hosted::billing::overrides`): a resume of a tenant billing suspends, any
//! suspension, and new limits on a tenant whose limits billing sets each record an override, and
//! the organization's audit log says what the operator did (without the reason, which is the
//! operator's).

use laravel::db;
use laravel::inertia::HttpResponse;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use super::tenants::TenantAddress;
use super::{Operator, back, configured, refusal, tenant_path};
use crate::cache::{CreatedTenant, Provisioning, TenantId, TenantLimits};
use crate::config::billing::Billing;
use crate::config::mode::AppMode;
use crate::hosted::billing::overrides::{self, limits_basis, status_basis};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{
    AuditAction, AuditEntry, ConsoleAction, ConsoleAuditEntry, ConsoleRecord, Organization, OrganizationStatus,
    OverrideKind,
};

/// A reason is what the audit keeps of why; it is required and at most this long.
pub const REASON_CHARS_MAX: usize = 500;

#[laravel::input]
#[validate(anyone)]
pub struct StatusChange {
    #[validate(required, max_length(16))]
    pub status: String,
    #[validate(required, max_length(500))]
    pub reason: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct QuotaChange {
    /// Bytes; empty is no limit.
    #[validate(max_length(20))]
    pub hard_bytes: Option<String>,
    #[validate(max_length(20))]
    pub egress_bytes: Option<String>,
    #[validate(required, max_length(10))]
    pub rate: String,
    #[validate(required, max_length(10))]
    pub burst: String,
    #[validate(required, max_length(500))]
    pub reason: String,
}

const UNKNOWN_STATUS: &str = "A tenant is either active or suspended.";
const BAD_LIMITS: &str = "The stored bytes and the egress are whole numbers of bytes, or empty for no limit; the rate \
                          and the burst are whole numbers from 1.";
const NO_REASON: &str = "Say why: the reason goes into the console's audit log.";

fn limits_json(tenant: &CreatedTenant) -> Value {
    serde_json::to_value(TenantLimits::from(tenant)).unwrap_or(Value::Null)
}

fn state_json(tenant: &CreatedTenant) -> Value {
    json!({ "status": tenant.status, "suspended_at": tenant.suspended_at })
}

fn reason_of(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= REASON_CHARS_MAX).then_some(text)
}

pub async fn store(
    operator: Operator,
    provisioning: Inject<Provisioning>,
    Params(address): Params<TenantAddress>,
    Valid(form): Valid<StatusChange>,
) -> laravel::Result<HttpResponse> {
    let Ok(tenant) = address.tenant().parse::<TenantId>() else {
        return Err(laravel::abort(404));
    };
    let page = tenant_path(&tenant);
    let admin = match configured(&provisioning) {
        Ok(admin) => admin,
        Err(message) => return back(&page, Notice::error(message)),
    };
    let suspend = match form.status.as_str() {
        "suspended" => true,
        "active" => false,
        _ => return back(&page, Notice::error(UNKNOWN_STATUS)),
    };
    let Some(reason) = reason_of(&form.reason) else {
        return back(&page, Notice::error(NO_REASON));
    };
    let before = match admin.tenant(&tenant).await {
        Ok(before) => before,
        Err(error) => return back(&page, Notice::error(refusal(&error, "tenants:read"))),
    };
    let changed = match suspend {
        true => admin.suspend_tenant(&tenant).await,
        false => admin.resume_tenant(&tenant).await,
    };
    let after = match changed {
        Ok(after) => after,
        Err(error) => {
            tracing::warn!(%error, tenant = %tenant, "the cache server did not change the tenant's status");
            return back(&page, Notice::error(refusal(&error, "tenants:write")));
        }
    };

    db::transaction(async |_| {
        let organization = owner_of(&tenant).await?;
        if let Some(organization) = &organization {
            hold_status(organization, suspend, &operator, reason).await?;
        }
        ConsoleAuditEntry::record(ConsoleRecord {
            actor: &operator.actor,
            action: if suspend {
                ConsoleAction::Suspended
            } else {
                ConsoleAction::Resumed
            },
            tenant: Some(tenant.as_str()),
            organization: organization
                .as_ref()
                .map(|organization| organization.public_id.as_str()),
            before: state_json(&before),
            after: state_json(&after),
            reason,
        })
        .await
    })
    .await?;

    let message = match suspend {
        true => "The tenant is suspended. Nobody can sign in to its caches, and its tokens stop working.",
        false => "The tenant is active again.",
    };
    back(&page, Notice::ok(message))
}

/// The organization that owns the tenant, in the hosted service.
async fn owner_of(tenant: &TenantId) -> laravel::Result<Option<Organization>> {
    if !laravel::config().section::<AppMode>().hosted {
        return Ok(None);
    }

    Organization::first_where(Organization::tenant_id.eq(tenant.as_str())).await
}

/// The operator's word over billing on the tenant's status, and the organization's audit row.
///
/// - A suspension holds until an operator resumes: billing never resumes it.
/// - A resume of a tenant billing suspends now holds until billing's state changes. The app no
///   longer counts the tenant as suspended for billing, and a lapsed organization is active again
///   (its teardown stops), as billing's own resume does.
/// - A resume of a tenant billing does not suspend ends any override of the status.
async fn hold_status(
    organization: &Organization,
    suspend: bool,
    operator: &Operator,
    reason: &str,
) -> laravel::Result<()> {
    let billing = laravel::config().section::<Billing>().clone();
    let now = Timestamp::from(laravel::now());
    if suspend {
        overrides::hold(
            organization,
            OverrideKind::Status,
            "suspended",
            None,
            &operator.actor,
            reason,
        )
        .await?;
    } else {
        let basis = status_basis(&billing, organization, now);
        if basis == "active" {
            overrides::release(organization, OverrideKind::Status, &operator.actor, reason).await?;
        } else {
            overrides::hold(
                organization,
                OverrideKind::Status,
                "active",
                Some(basis),
                &operator.actor,
                reason,
            )
            .await?;
        }
        let lapsed = organization.is_lapsed();
        update!(Organization::query().filter(Organization::id.eq(organization.id)) {
            billing_suspended_at: None::<Timestamp>,
            status: if lapsed { OrganizationStatus::Active } else { organization.status },
            delete_after: if lapsed { None } else { organization.delete_after },
            updated_at: laravel::now(),
        })
        .await?;
        if lapsed {
            AuditEntry::record(
                organization.id,
                None,
                AuditAction::DeletionStopped,
                &organization.name,
                json!({ "tenant": organization.tenant_id }),
            )
            .await?;
        }
    }

    AuditEntry::record(
        organization.id,
        None,
        if suspend {
            AuditAction::OperatorSuspended
        } else {
            AuditAction::OperatorResumed
        },
        &organization.name,
        json!({ "tenant": organization.tenant_id }),
    )
    .await
}

fn parse_limits(form: &QuotaChange) -> Option<TenantLimits> {
    let bytes = |text: &Option<String>| -> Option<Option<u64>> {
        match text.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
            None => Some(None),
            Some(text) => text.parse::<u64>().ok().map(Some),
        }
    };
    let positive = |text: &str| text.trim().parse::<u32>().ok().filter(|value| *value >= 1);

    Some(TenantLimits {
        hard_bytes: bytes(&form.hard_bytes)?,
        egress_bytes: bytes(&form.egress_bytes)?,
        rate: positive(&form.rate)?,
        burst: positive(&form.burst)?,
    })
}

pub async fn update_quota(
    operator: Operator,
    provisioning: Inject<Provisioning>,
    Params(address): Params<TenantAddress>,
    Valid(form): Valid<QuotaChange>,
) -> laravel::Result<HttpResponse> {
    let Ok(tenant) = address.tenant().parse::<TenantId>() else {
        return Err(laravel::abort(404));
    };
    let page = tenant_path(&tenant);
    let admin = match configured(&provisioning) {
        Ok(admin) => admin,
        Err(message) => return back(&page, Notice::error(message)),
    };
    let Some(limits) = parse_limits(&form) else {
        return back(&page, Notice::error(BAD_LIMITS));
    };
    let Some(reason) = reason_of(&form.reason) else {
        return back(&page, Notice::error(NO_REASON));
    };
    let before = match admin.tenant(&tenant).await {
        Ok(before) => before,
        Err(error) => return back(&page, Notice::error(refusal(&error, "tenants:read"))),
    };
    let after = match admin.set_limits(&tenant, &limits).await {
        Ok(after) => after,
        Err(error) => {
            tracing::warn!(%error, tenant = %tenant, "the cache server did not set the tenant's limits");
            return back(&page, Notice::error(refusal(&error, "tenants:write")));
        }
    };

    db::transaction(async |_| {
        let organization = owner_of(&tenant).await?;
        if let Some(organization) = &organization {
            hold_limits(organization, &after, &operator, reason).await?;
        }
        ConsoleAuditEntry::record(ConsoleRecord {
            actor: &operator.actor,
            action: ConsoleAction::QuotaSet,
            tenant: Some(tenant.as_str()),
            organization: organization
                .as_ref()
                .map(|organization| organization.public_id.as_str()),
            before: limits_json(&before),
            after: limits_json(&after),
            reason,
        })
        .await
    })
    .await?;

    back(&page, Notice::ok("The tenant's limits are set."))
}

/// New limits on a tenant whose limits billing sets hold until the plan changes. The app keeps the
/// limits the tenant has now, so billing sets its plan's again once the override ends.
async fn hold_limits(
    organization: &Organization,
    after: &CreatedTenant,
    operator: &Operator,
    reason: &str,
) -> laravel::Result<()> {
    let billing = laravel::config().section::<Billing>().clone();
    let now = Timestamp::from(laravel::now());
    let set = serde_json::to_string(&TenantLimits::from(after))?;
    if let Some(basis) = limits_basis(&billing, organization, now) {
        overrides::hold(
            organization,
            OverrideKind::Limits,
            &set,
            Some(basis),
            &operator.actor,
            reason,
        )
        .await?;
    }
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        tenant_limits: Some(set),
        updated_at: laravel::now(),
    })
    .await?;

    AuditEntry::record(
        organization.id,
        None,
        AuditAction::OperatorQuotaSet,
        &organization.name,
        json!({ "tenant": organization.tenant_id }),
    )
    .await
}
