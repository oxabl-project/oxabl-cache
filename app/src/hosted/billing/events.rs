//! What each Stripe event changes on the organization, in the database only. The server calls
//! that follow (the tenant's limits, a suspension or a resume) are `super::rules::reconcile`'s.
//!
//! Stripe may deliver events late, twice or out of order. The app never assumes an order:
//!
//! - A subscription event carries the subscription's whole state. The organization keeps the
//!   state of the newest event (`subscription_changed_at`, the event's `created`): an older event
//!   for the same subscription changes nothing, and a cancelled subscription stays cancelled,
//!   since Stripe never revives one.
//! - A completed Checkout session says only that the subscription started (and whether it was
//!   paid). Stripe makes it a second or so after the subscription's own `created` event, and may
//!   deliver it first, so its time is compared but never kept: the subscription's events, which
//!   carry its item and paid period, are never older than it.
//! - Another subscription id replaces the kept one only when the kept one has ended, or when the
//!   new one is not ended and its event is not older. A late event of a replaced subscription
//!   changes nothing.
//! - `invoice.paid` and `invoice.payment_failed` each keep their newest time. A failure older than
//!   the last payment changes nothing; a payment ends the grace only when it is not older than
//!   the failure that started it.

use laravel::db::{self, values};
use laravel::mail;
use laravel::model::update;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::{Map, Value, json};

use super::stripe::is_stripe_id;
use crate::config::billing::Billing;
use crate::hosted::notices::mail::NoticeMail;
use crate::hosted::notices::send::recipients;
use crate::hosted::organizations::hold;
use crate::hosted::teardown;
use crate::models::{AuditAction, AuditEntry, NoticeKind, Organization, OrganizationStatus, StripeEventRecord};

/// The days of grace after a failed payment, before the tenant is suspended.
pub const GRACE_DAYS: i64 = 7;

/// The event types the app acts on. Any other type is stored and ignored.
pub const HANDLED: [&str; 6] = [
    "checkout.session.completed",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "invoice.paid",
    "invoice.payment_failed",
];

/// One Stripe event, as its signed body gives it.
#[derive(Debug, Clone)]
pub struct StripeEvent {
    pub id: String,
    pub kind: String,
    /// When Stripe made the event.
    pub created: Timestamp,
    /// `data.object`: the checkout session, subscription or invoice.
    pub object: Map<String, Value>,
}

/// Whether a Stripe subscription status is one the customer has paid or is paying for.
pub fn is_live(status: &str) -> bool {
    matches!(status, "active" | "trialing" | "past_due")
}

/// Whether a Stripe subscription status is final: the subscription ended.
pub fn is_ended(status: &str) -> bool {
    matches!(status, "canceled" | "incomplete_expired")
}

/// A subscription's state, from a subscription event or a completed Checkout session.
#[derive(Debug, Clone)]
struct SubscriptionState {
    id: String,
    status: String,
    /// The configuration's plan for the subscription's price; `None` when unknown.
    plan: Option<String>,
    item: Option<String>,
    /// The end of the period paid for.
    paid_until: Option<Timestamp>,
    at: Timestamp,
    /// Whether the state is the subscription's own (a subscription event), rather than a
    /// Checkout session's account of it.
    own: bool,
}

/// The organization of the event, when one is found. The caller reconciles its tenant after
/// the transaction.
pub async fn apply(event: &StripeEvent) -> laravel::Result<Option<i64>> {
    let billing = laravel::config().section::<Billing>().clone();
    match event.kind.as_str() {
        "checkout.session.completed" => checkout_completed(&billing, event).await,
        "customer.subscription.created" | "customer.subscription.updated" | "customer.subscription.deleted" => {
            let Some(organization) = by_customer(&event.object).await? else {
                return Ok(None);
            };
            let Some(state) = subscription_of(&billing, &event.object, event.created) else {
                tracing::warn!(event = %event.id, "a subscription event without a subscription's shape");
                return Ok(None);
            };
            apply_subscription(&billing, organization, state).await
        }
        "invoice.paid" => invoice_paid(event).await,
        "invoice.payment_failed" => payment_failed(event).await,
        _ => Ok(None),
    }
}

/// The organization whose Stripe customer the object names.
async fn by_customer(object: &Map<String, Value>) -> laravel::Result<Option<Organization>> {
    let Some(customer) = id_in(object.get("customer")).filter(|id| is_stripe_id(id, "cus_")) else {
        return Ok(None);
    };

    Organization::first_where(Organization::stripe_customer_id.eq(customer)).await
}

/// An id, given as text or as an expanded object with its `id`.
fn id_in(value: Option<&Value>) -> Option<&str> {
    match value? {
        Value::String(id) => Some(id),
        Value::Object(object) => object.get("id")?.as_str(),
        _ => None,
    }
}

fn time_of(value: Option<&Value>) -> Option<Timestamp> {
    Timestamp::from_second(value?.as_i64()?).ok()
}

/// A subscription's state from its object. Both shapes of Stripe's API are read: the period's end
/// on the subscription (older versions) or on its item (newer ones).
fn subscription_of(billing: &Billing, object: &Map<String, Value>, at: Timestamp) -> Option<SubscriptionState> {
    let id = object.get("id")?.as_str().filter(|id| is_stripe_id(id, "sub_"))?;
    let status = object.get("status")?.as_str()?;
    let item = object
        .get("items")
        .and_then(|items| items.get("data"))
        .and_then(|data| data.get(0));
    let price = item
        .and_then(|item| id_in(item.get("price")))
        .filter(|price| is_stripe_id(price, "price_"));
    let plan = price
        .and_then(|price| billing.plan_with_price(price))
        .map(|plan| plan.name.clone());
    if price.is_some() && plan.is_none() {
        tracing::warn!(
            subscription = id,
            "the subscription's price is no configured plan; the plan stays"
        );
    }
    let period_end = time_of(object.get("current_period_end"))
        .or_else(|| item.and_then(|item| time_of(item.get("current_period_end"))));
    let paid_until = if is_ended(status) {
        period_end.or_else(|| time_of(object.get("ended_at"))).or(Some(at))
    } else {
        period_end
    };

    Some(SubscriptionState {
        id: id.to_owned(),
        status: status.to_owned(),
        plan,
        item: item
            .and_then(|item| item.get("id")?.as_str())
            .filter(|item| is_stripe_id(item, "si_"))
            .map(str::to_owned),
        paid_until,
        at,
        own: true,
    })
}

/// A Checkout session of this app's, completed: the subscription it started, with the plan the
/// session named. Its item and period come with the subscription's own events.
async fn checkout_completed(billing: &Billing, event: &StripeEvent) -> laravel::Result<Option<i64>> {
    let object = &event.object;
    if object.get("mode").and_then(Value::as_str) != Some("subscription") {
        return Ok(None);
    }
    let Some(public_id) = object
        .get("client_reference_id")
        .and_then(Value::as_str)
        .filter(|id| Organization::is_public_id(id))
    else {
        return Ok(None);
    };
    let Some(organization) = Organization::first_where(Organization::public_id.eq(public_id)).await? else {
        return Ok(None);
    };
    let customer = id_in(object.get("customer"));
    if customer.is_none() || customer != organization.stripe_customer_id.as_deref() {
        tracing::warn!(event = %event.id, "a Checkout session for another customer than the organization's");
        return Ok(None);
    }
    let Some(subscription) = id_in(object.get("subscription")).filter(|id| is_stripe_id(id, "sub_")) else {
        return Ok(None);
    };
    let paid = matches!(
        object.get("payment_status").and_then(Value::as_str),
        Some("paid" | "no_payment_required")
    );
    let plan = object
        .get("metadata")
        .and_then(|metadata| metadata.get("plan"))
        .and_then(Value::as_str)
        .and_then(|name| billing.plans.as_ref()?.named(name))
        .filter(|plan| !plan.is_default())
        .map(|plan| plan.name.clone());
    let state = SubscriptionState {
        id: subscription.to_owned(),
        status: if paid { "active" } else { "incomplete" }.to_owned(),
        plan,
        item: None,
        paid_until: None,
        at: event.created,
        own: false,
    };

    apply_subscription(billing, organization, state).await
}

/// Keeps the subscription's state when it is newer than the kept one (see the module's rules).
async fn apply_subscription(
    billing: &Billing,
    organization: Organization,
    state: SubscriptionState,
) -> laravel::Result<Option<i64>> {
    hold(&organization).await?;
    let organization = Organization::find_or_fail(organization.id).await?;
    let kept_status = organization.subscription_status.as_deref().unwrap_or_default();
    let kept_at = organization.subscription_changed_at;
    let same = organization.stripe_subscription_id.as_deref() == Some(state.id.as_str());
    let newer = kept_at.is_none_or(|kept| state.at >= kept);
    let take = if same {
        newer && !(is_ended(kept_status) && !is_ended(&state.status))
    } else {
        organization.stripe_subscription_id.is_none() || is_ended(kept_status) || (newer && !is_ended(&state.status))
    };
    if !take {
        tracing::info!(organization = %organization.public_id, "an older subscription event changes nothing");
        return Ok(Some(organization.id));
    }

    let plan = state.plan.clone().or_else(|| organization.plan.clone());
    let item = state
        .item
        .clone()
        .or_else(|| same.then(|| organization.stripe_subscription_item_id.clone()).flatten());
    let paid_until = state
        .paid_until
        .or_else(|| same.then_some(organization.paid_until).flatten());
    // A subscription paid for that replaces another starts clean: the other's grace is over.
    let replaces = !same && organization.stripe_subscription_id.is_some();
    let grace_ends_at = if replaces && is_live(&state.status) {
        None
    } else {
        organization.grace_ends_at
    };
    let (status, delete_after) = next_status(billing, &organization, &state, paid_until);

    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        plan: plan.clone(),
        stripe_subscription_id: Some(state.id.clone()),
        stripe_subscription_item_id: item,
        subscription_status: Some(state.status.clone()),
        subscription_changed_at: if state.own { Some(state.at) } else { kept_at },
        paid_until: paid_until,
        grace_ends_at: grace_ends_at,
        status: status,
        delete_after: delete_after,
        updated_at: laravel::now(),
    })
    .await?;

    if !same || kept_status != state.status || plan != organization.plan {
        AuditEntry::record(
            organization.id,
            None,
            AuditAction::SubscriptionChanged,
            &organization.name,
            json!({ "status": state.status, "plan": plan }),
        )
        .await?;
    }
    if organization.is_lapsed() && status == OrganizationStatus::Active {
        AuditEntry::record(
            organization.id,
            None,
            AuditAction::DeletionStopped,
            &organization.name,
            json!({ "tenant": organization.tenant_id, "subscription": state.id }),
        )
        .await?;
    }

    Ok(Some(organization.id))
}

/// A lapsed organization with a subscription paid for again is in use again: the teardown stops.
/// One whose subscription ended while its tenant is suspended for billing already lapses now,
/// with the teardown 31 days after the later of that suspension and the end of the paid period.
fn next_status(
    billing: &Billing,
    organization: &Organization,
    state: &SubscriptionState,
    paid_until: Option<Timestamp>,
) -> (OrganizationStatus, Option<Timestamp>) {
    let kept = (organization.status, organization.delete_after);
    match organization.status {
        OrganizationStatus::Lapsed if is_live(&state.status) => (OrganizationStatus::Active, None),
        OrganizationStatus::Active if is_ended(&state.status) && !falls_back_to_free(billing) => {
            match organization.billing_suspended_at {
                Some(suspended) => (OrganizationStatus::Lapsed, Some(lapse_until(suspended, paid_until))),
                None => kept,
            }
        }
        _ => kept,
    }
}

/// Whether an ended subscription falls back to the default plan, a free tier, rather than to a
/// suspension and the teardown.
pub fn falls_back_to_free(billing: &Billing) -> bool {
    billing.plans.as_ref().is_some_and(|plans| plans.default_plan().free)
}

/// When the teardown sweep may delete a lapsed organization: 31 days after the later of the
/// server's suspension and the end of the paid period. The server's own hold is 30 days from its
/// suspension, so the sweep's delete is never early.
pub fn lapse_until(suspended_at: Timestamp, paid_until: Option<Timestamp>) -> Timestamp {
    let from = paid_until.map_or(suspended_at, |paid| paid.max(suspended_at));

    from.checked_add(SignedDuration::from_hours(teardown::DELETE_AFTER_DAYS * 24))
        .unwrap_or(from)
}

/// The organization of an invoice, unless the invoice belongs to another subscription than the
/// organization's live one.
async fn invoice_organization(event: &StripeEvent) -> laravel::Result<Option<Organization>> {
    let Some(organization) = by_customer(&event.object).await? else {
        return Ok(None);
    };
    let subscription = id_in(event.object.get("subscription")).or_else(|| {
        id_in(
            event
                .object
                .get("parent")
                .and_then(|parent| parent.get("subscription_details"))
                .and_then(|details| details.get("subscription")),
        )
    });
    let kept = organization.stripe_subscription_id.as_deref();
    let kept_live = organization.subscription_status.as_deref().is_some_and(is_live);
    if let (Some(invoiced), Some(kept)) = (subscription, kept)
        && invoiced != kept
        && kept_live
    {
        tracing::info!(organization = %organization.public_id, "an invoice of another subscription changes nothing");
        return Ok(None);
    }
    hold(&organization).await?;

    Organization::find(organization.id).await
}

async fn invoice_paid(event: &StripeEvent) -> laravel::Result<Option<i64>> {
    let Some(organization) = invoice_organization(event).await? else {
        return Ok(None);
    };
    let paid_at = organization
        .paid_at
        .map_or(event.created, |kept| kept.max(event.created));
    let ends_grace = organization.grace_ends_at.is_some()
        && organization
            .payment_failed_at
            .is_none_or(|failed| failed <= event.created);
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        paid_at: Some(paid_at),
        grace_ends_at: if ends_grace { None } else { organization.grace_ends_at },
        updated_at: laravel::now(),
    })
    .await?;
    if ends_grace {
        AuditEntry::record(
            organization.id,
            None,
            AuditAction::PaymentRecovered,
            &organization.name,
            json!({}),
        )
        .await?;
    }

    Ok(Some(organization.id))
}

/// A failed payment starts the 7 days of grace, from when it failed, unless a payment after it
/// is known already. Each failure mails the owners and billing.
async fn payment_failed(event: &StripeEvent) -> laravel::Result<Option<i64>> {
    let Some(organization) = invoice_organization(event).await? else {
        return Ok(None);
    };
    if organization.paid_at.is_some_and(|paid| paid > event.created) {
        tracing::info!(organization = %organization.public_id, "a failure older than the last payment changes nothing");
        return Ok(Some(organization.id));
    }
    let failed_at = organization
        .payment_failed_at
        .map_or(event.created, |kept| kept.max(event.created));
    let grace_ends_at = match organization.grace_ends_at {
        Some(kept) => kept,
        None => event
            .created
            .checked_add(SignedDuration::from_hours(GRACE_DAYS * 24))
            .map_err(|error| laravel::Error::msg(format!("the grace's end: {error}")))?,
    };
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        payment_failed_at: Some(failed_at),
        grace_ends_at: Some(grace_ends_at),
        updated_at: laravel::now(),
    })
    .await?;
    AuditEntry::record(
        organization.id,
        None,
        AuditAction::PaymentFailed,
        &organization.name,
        json!({ "grace_ends_at": grace_ends_at.as_second() }),
    )
    .await?;

    let mut data = Map::new();
    data.insert("grace_ends_at".to_owned(), json!(grace_ends_at.as_second()));
    for user in recipients(&organization, NoticeKind::PaymentFailed).await? {
        mail::to(&user)
            .queue(NoticeMail::new(NoticeKind::PaymentFailed, &organization, &data))
            .await?;
    }

    Ok(Some(organization.id))
}

/// Stores the event once by its id and applies it, in one transaction. A redelivered event
/// (its id stored already) changes nothing: `None`.
pub async fn receive(event: &StripeEvent) -> laravel::Result<Option<Option<i64>>> {
    db::transaction(async |_| {
        let inserted = db::table("stripe_events")
            .insert_or_ignore(values! {
                event_id: event.id.as_str(),
                kind: event.kind.as_str(),
                organization_id: None::<i64>,
                occurred_at: event.created,
                received_at: Timestamp::from(laravel::now()),
            })
            .await?;
        if inserted == 0 {
            return Ok(None);
        }
        let organization = apply(event).await?;
        if let Some(organization) = organization {
            update!(StripeEventRecord::query().filter(StripeEventRecord::event_id.eq(event.id.as_str())) {
                organization_id: Some(organization),
            })
            .await?;
        }

        Ok(Some(organization))
    })
    .await
}
