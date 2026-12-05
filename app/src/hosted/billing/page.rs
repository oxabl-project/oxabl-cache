//! `/orgs/{org}/billing`: the organization's plan, its subscription and its usage against the
//! plan, for owners and billing. A plan is chosen through Stripe Checkout (no subscription yet)
//! or the customer portal's confirmation of the change (a subscription paid for); the portal also
//! opens on its own, for the payment method and the invoices.

use laravel::http::{Next, middleware};
use laravel::inertia::{self, HttpResponse, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::{Timestamp, tz};
use serde::Serialize;
use serde_json::json;

use super::events::is_live;
use super::rules::{effective_plan, subscription_over};
use super::stripe::{PlanChange, Stripe, StripeError};
use crate::config::billing::{Billing, Plan};
use crate::hosted::accounts::recent;
use crate::hosted::organizations::Current;
use crate::hosted::usage;
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{AuditAction, AuditEntry, Organization, OrganizationPolicy, User};

const BILLING_ONLY: &str = "Only an owner or billing manages the organization's billing.";
const NOT_CONFIGURED: &str = "Billing is not configured on this service. Nothing changed.";
const UNKNOWN_PLAN: &str = "That plan is not offered. Pick one of the plans on this page.";
const SAME_PLAN: &str = "The organization is on that plan already.";
const NO_CUSTOMER: &str = "The organization has no Stripe customer yet: choose a plan first.";

/// The guard of the billing pages: owners and billing. Anyone else in the organization gets 403.
#[middleware]
pub async fn billing_manager(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(current) = request.extension::<Current>().cloned() else {
        return Err(laravel::abort(404));
    };
    if !current.membership.can(OrganizationPolicy::manage_billing, ()).await? {
        return Err(laravel::abort_with(403, BILLING_ONLY));
    }

    Ok(next.run(request).await)
}

/// The guard of the billing writes: a re-authentication in the last ten minutes, with the second
/// factor when the account has it. Without one nothing goes to Stripe, and the person goes to
/// `/confirm-password` and back to the billing page.
#[middleware]
pub async fn recently_confirmed(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(current) = request.extension::<Current>().cloned() else {
        return Err(laravel::abort(404));
    };
    let user: Option<User> = request.user().await?;
    let session = request.session()?;
    if user.is_some_and(|user| recent::is_recent(session, &user)) {
        return Ok(next.run(request).await);
    }

    Ok(recent::ask_for_confirmation_then(
        &request,
        &format!("{}/billing", current.organization.path()),
    ))
}

#[laravel::query]
pub struct BillingQuery {
    pub checkout: Option<String>,
}

#[derive(Serialize)]
struct PlanProp {
    name: String,
    title: String,
    price_label: Option<String>,
    hard_bytes: u64,
    egress_bytes: u64,
    current: bool,
    /// The plan's stored quota is below the organization's stored bytes.
    below_usage: bool,
}

#[derive(Serialize)]
struct UsageProp {
    month: String,
    read_at: i64,
    stored_byte_days: i64,
    /// The month's stored bytes on average: byte-days over the days of the month so far.
    stored_bytes: i64,
}

fn plan_prop(plan: &Plan, current: Option<&Plan>, stored: Option<i64>) -> PlanProp {
    PlanProp {
        name: plan.name.clone(),
        title: plan.title.clone(),
        price_label: plan.price_label.clone(),
        hard_bytes: plan.limits.hard_bytes,
        egress_bytes: plan.limits.egress_bytes,
        current: current.is_some_and(|current| current.name == plan.name),
        below_usage: is_below(plan, stored),
    }
}

fn is_below(plan: &Plan, stored: Option<i64>) -> bool {
    stored.is_some_and(|stored| u64::try_from(stored).is_ok_and(|stored| plan.limits.hard_bytes < stored))
}

/// This month's stored bytes, from the daily usage job: the byte-days over the days of the month
/// up to the read. The server gives operators no current figure; an average is what the job keeps.
async fn usage_of(organization: &Organization) -> laravel::Result<Option<UsageProp>> {
    if organization.tenant_id.is_none() {
        return Ok(None);
    }
    let month = usage::month_of(usage::today());
    let Some((metrics, read_at)) = usage::of(organization, &month).await? else {
        return Ok(None);
    };
    let byte_days = metrics
        .iter()
        .find(|(metric, _)| metric == "stored_byte_days")
        .map_or(0, |(_, value)| *value);
    let days = i64::from(read_at.to_zoned_datetime(tz::TimeZone::UTC).day()).max(1);

    Ok(Some(UsageProp {
        month,
        read_at: read_at.as_second(),
        stored_byte_days: byte_days,
        stored_bytes: byte_days / days,
    }))
}

pub async fn show(current: Current, Query(query): Query<BillingQuery>) -> laravel::Result<Page> {
    let organization = &current.organization;
    let billing = laravel::config().section::<Billing>().clone();
    let now = Timestamp::from(laravel::now());
    let usage = usage_of(organization).await?;
    let stored = usage.as_ref().map(|usage| usage.stored_bytes);
    let plan = effective_plan(&billing, organization, now);
    let plans: Vec<PlanProp> = billing
        .plans
        .as_ref()
        .map(|plans| plans.paid().map(|each| plan_prop(each, plan, stored)).collect())
        .unwrap_or_default();
    let status = organization.subscription_status.as_deref();
    let checkout = query
        .checkout
        .filter(|checkout| matches!(checkout.as_str(), "done" | "canceled"));

    Ok(inertia::render(
        "Billing",
        props! {
            organization => props! {
                id => &organization.public_id,
                name => &organization.name,
                has_tenant => organization.tenant_id.is_some(),
                lapsed => organization.is_lapsed(),
                delete_after => organization.delete_after.map(|at| at.as_second()),
            },
            configured => billing.is_configured(),
            plan => plan.map(|plan| plan_prop(plan, Some(plan), stored)),
            plans => plans,
            subscription => props! {
                status => status,
                live => status.is_some_and(is_live),
                over => subscription_over(organization, now),
                paid_until => organization.paid_until.map(|at| at.as_second()),
                grace_ends_at => organization.grace_ends_at.map(|at| at.as_second()),
                suspended => organization.billing_suspended_at.is_some(),
            },
            has_customer => organization.stripe_customer_id.is_some(),
            manager => current.membership.can(OrganizationPolicy::manage_members, ()).await?,
            usage => usage,
            checkout => checkout,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct PlanChoice {
    #[validate(required, max_length(32))]
    plan: String,
    /// The person read that the plan's quota is below the organization's stored bytes.
    #[validate(max_length(8))]
    below_usage: Option<String>,
}

/// A plan chosen: Checkout without a subscription paid for, else the portal's confirmation of the
/// change. A plan whose quota is below the stored bytes needs the person's word first.
pub async fn store(current: Current, Valid(form): Valid<PlanChoice>) -> laravel::Result<HttpResponse> {
    let organization = &current.organization;
    let billing = laravel::config().section::<Billing>().clone();
    let Some(stripe) = Stripe::from_config(&billing) else {
        return back(organization, Notice::error(NOT_CONFIGURED));
    };
    let Some(plan) = billing
        .plans
        .as_ref()
        .and_then(|plans| plans.named(&form.plan))
        .filter(|plan| !plan.is_default())
    else {
        return back(organization, Notice::error(UNKNOWN_PLAN));
    };
    let live = organization.subscription_status.as_deref().is_some_and(is_live);
    if live && organization.plan.as_deref() == Some(plan.name.as_str()) {
        return back(organization, Notice::error(SAME_PLAN));
    }
    let stored = usage_of(organization).await?.map(|usage| usage.stored_bytes);
    let agreed = matches!(form.below_usage.as_deref(), Some("1" | "on" | "true"));
    if is_below(plan, stored) && !agreed {
        return back(
            organization,
            Notice::error(format!(
                "The {} plan stores less than the organization stores now. Writes fail until usage drops \
                 below its quota. Confirm that you understand to choose it.",
                plan.title
            )),
        );
    }
    let customer = match customer_of(&stripe, organization).await? {
        Ok(customer) => customer,
        Err(error) => return stripe_failed(organization, &error),
    };
    let page = billing_page(organization);

    let (session, action) = match (live, organization.stripe_subscription_id.as_deref()) {
        (true, Some(subscription)) => {
            let change = organization
                .stripe_subscription_item_id
                .as_deref()
                .zip(plan.price.as_deref())
                .map(|(item, price)| PlanChange {
                    subscription,
                    item,
                    price,
                });
            (stripe.portal(&customer, &page, change).await, AuditAction::PortalOpened)
        }
        _ => (
            stripe.checkout(organization, &customer, plan, &page).await,
            AuditAction::CheckoutStarted,
        ),
    };
    let session = match session {
        Ok(session) => session,
        Err(error) => return stripe_failed(organization, &error),
    };
    AuditEntry::record(
        organization.id,
        Some(current.membership.user_id),
        action,
        &organization.name,
        json!({ "plan": plan.name, "below_usage": is_below(plan, stored) }),
    )
    .await?;

    inertia::location(session.url)
}

/// The customer portal on its own: the payment method, the invoices, and cancelling.
pub async fn portal(current: Current) -> laravel::Result<HttpResponse> {
    let organization = &current.organization;
    let billing = laravel::config().section::<Billing>().clone();
    let Some(stripe) = Stripe::from_config(&billing) else {
        return back(organization, Notice::error(NOT_CONFIGURED));
    };
    let Some(customer) = organization.stripe_customer_id.as_deref() else {
        return back(organization, Notice::error(NO_CUSTOMER));
    };
    let session = match stripe.portal(customer, &billing_page(organization), None).await {
        Ok(session) => session,
        Err(error) => return stripe_failed(organization, &error),
    };
    AuditEntry::record(
        organization.id,
        Some(current.membership.user_id),
        AuditAction::PortalOpened,
        &organization.name,
        json!({}),
    )
    .await?;

    inertia::location(session.url)
}

/// The organization's Stripe customer, made the first time. When two requests make one at once,
/// the first stored wins, and the idempotency key makes them one customer anyway.
async fn customer_of(stripe: &Stripe, organization: &Organization) -> laravel::Result<Result<String, StripeError>> {
    if let Some(customer) = &organization.stripe_customer_id {
        return Ok(Ok(customer.clone()));
    }
    let customer = match stripe.create_customer(organization).await {
        Ok(customer) => customer,
        Err(error) => return Ok(Err(error)),
    };
    let stored = update!(Organization::query()
        .filter(Organization::id.eq(organization.id))
        .filter(Organization::stripe_customer_id.is_null()) {
        stripe_customer_id: Some(customer.clone()),
        updated_at: laravel::now(),
    })
    .await?;
    if stored == 0 {
        let kept = Organization::find_or_fail(organization.id).await?.stripe_customer_id;
        return Ok(Ok(kept.unwrap_or(customer)));
    }

    Ok(Ok(customer))
}

fn billing_page(organization: &Organization) -> String {
    laravel::url::to(&format!("{}/billing", organization.path()))
}

fn stripe_failed(organization: &Organization, error: &StripeError) -> laravel::Result<HttpResponse> {
    tracing::warn!(%error, organization = %organization.public_id, "a call to Stripe failed");

    back(
        organization,
        Notice::error(format!(
            "Stripe did not take the request ({error}). Nothing changed; try again."
        )),
    )
}

fn back(organization: &Organization, notice: Notice) -> laravel::Result<HttpResponse> {
    inertia::flash("notice", notice)?;

    inertia::location(format!("{}/billing", organization.path()))
}
