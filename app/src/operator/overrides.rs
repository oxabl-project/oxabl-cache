//! `DELETE /console/tenants/{tenant}/overrides/{kind}`: an operator clears an override of the
//! organization's billing, with a reason, and hands that part of the tenant back to billing, which
//! applies its rules at once (the job `billing.reconcile`). Hosted only.

use laravel::db;
use laravel::inertia::HttpResponse;
use laravel::prelude::*;
use serde::Deserialize;

use super::{Operator, back, tenant_path};
use crate::cache::TenantId;
use crate::hosted::billing::overrides;
use crate::hosted::billing::rules::ReconcileBilling;
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{Organization, OverrideKind};

#[derive(Deserialize)]
pub struct OverrideAddress {
    tenant: String,
    kind: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct Clearing {
    #[validate(required, max_length(500))]
    pub reason: String,
}

const NONE_HELD: &str = "There is no such override on this tenant. Nothing changed.";

pub async fn destroy(
    operator: Operator,
    Params(address): Params<OverrideAddress>,
    Valid(form): Valid<Clearing>,
) -> laravel::Result<HttpResponse> {
    let (Ok(tenant), Some(kind)) = (address.tenant.parse::<TenantId>(), OverrideKind::named(&address.kind)) else {
        return Err(laravel::abort(404));
    };
    let page = tenant_path(&tenant);
    let reason = form.reason.trim();
    if reason.is_empty() || reason.chars().count() > super::status::REASON_CHARS_MAX {
        return back(
            &page,
            Notice::error("Say why: the reason goes into the console's audit log."),
        );
    }
    let Some(organization) = Organization::first_where(Organization::tenant_id.eq(tenant.as_str())).await? else {
        return back(&page, Notice::error(NONE_HELD));
    };
    let released =
        db::transaction(async |_| overrides::release(&organization, kind, &operator.actor, reason).await).await?;
    if !released {
        return back(&page, Notice::error(NONE_HELD));
    }
    if let Err(error) = (ReconcileBilling {
        organization: organization.id,
    })
    .dispatch()
    .await
    {
        tracing::warn!(%error, organization = %organization.public_id, "billing did not take the tenant back at once; its daily run does");
    }

    back(
        &page,
        Notice::ok("The override is cleared. Billing applies its rules to the tenant again."),
    )
}
