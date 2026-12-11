//! The billing rules: each handled event's effect on the organization and on its tenant (the
//! recorded calls to the cache server), the grace of a failed payment, an ended subscription and
//! its teardown, and events that arrive late or out of order.

use app::models::{AuditEntry, Organization, OrganizationStatus};
use laravel::http::client;
use laravel::mail;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

use super::support::{
    GIB, ITEM, OTHER_SUBSCRIPTION, SUBSCRIPTION, at, billed, billed_with_a_free_tier, cache_server, checkout_session,
    deliver, event, fresh, invoice, now, recorded_tenant, server_calls, subscription, tenant_url, with_customer,
};
use crate::hosted::Team;
use crate::recorded::Recorded;
use app::hosted::notices::mail::NoticeMail;

const DAY: i64 = 86_400;

fn limits(hard: u64, egress: u64, rate: u32, burst: u32) -> Value {
    json!({"hard_bytes": hard, "egress_bytes": egress, "rate": rate, "burst": burst})
}

fn team_limits() -> Value {
    limits(50 * GIB, 500 * GIB, 50, 100)
}

fn suspend() -> (String, String, Value) {
    ("PATCH".to_owned(), String::new(), json!({"status": "suspended"}))
}

fn resume() -> (String, String, Value) {
    ("PATCH".to_owned(), String::new(), json!({"status": "active"}))
}

fn quota(limits: Value) -> (String, String, Value) {
    ("PUT".to_owned(), "/quota".to_owned(), limits)
}

/// The server's `suspended_at` in the recorded suspension, as the fake made now answers it.
fn recorded_suspension() -> Timestamp {
    at(
        Recorded::load("tenant_suspend.200").body.expect("a body")["suspended_at"]
            .as_i64()
            .expect("a time"),
    )
}

async fn team_with_tenant() -> Team {
    let team = Team::new("Example Works", Some(&recorded_tenant())).await;
    with_customer(&team).await;
    team
}

async fn actions(team: &Team) -> Vec<String> {
    AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(team.organization.id))
        .order_by(AuditEntry::id.asc())
        .get()
        .await
        .expect("a query")
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

async fn enforce(app: &Application) {
    app.command("billing:enforce").await.assert_successful();
}

#[laravel::test(app = billed)]
async fn a_completed_checkout_sets_the_plan_and_its_limits_on_the_tenant(app: Application) {
    let http = cache_server();
    let team = team_with_tenant().await;

    deliver(
        &app,
        &event(
            "evt_A",
            "checkout.session.completed",
            now(),
            checkout_session(&team.organization, "team"),
        ),
    )
    .await
    .assert_ok();

    let organization = fresh(&team).await;
    assert_eq!(
        (
            organization.plan.as_deref(),
            organization.stripe_subscription_id.as_deref(),
            organization.subscription_status.as_deref()
        ),
        (Some("team"), Some(SUBSCRIPTION), Some("active"))
    );
    assert_eq!(server_calls(&http), [quota(team_limits())]);
    assert!(actions(&team).await.contains(&"billing.quota_set".to_owned()));

    // The daily run finds the tenant as billing asks, and sends nothing more.
    enforce(&app).await;
    assert_eq!(server_calls(&http).len(), 1);
}

#[laravel::test(app = billed)]
async fn a_checkout_delivered_before_its_subscriptions_created_event_still_gets_the_item_and_paid_period(
    app: Application,
) {
    let _http = cache_server();
    let team = team_with_tenant().await;
    let t = now();
    let period_end = t + 31 * DAY;
    let kept = async || {
        let organization = fresh(&team).await;
        (
            organization.plan,
            organization.subscription_status,
            organization.stripe_subscription_item_id,
            organization.paid_until,
        )
    };

    // As the sandbox sent them: Stripe makes the session's event a second after the
    // subscription's, and the session's reaches the app first.
    let session = event(
        "evt_SessionFirst",
        "checkout.session.completed",
        t,
        checkout_session(&team.organization, "team"),
    );
    deliver(&app, &session).await.assert_ok();
    let created = event(
        "evt_CreatedSecond",
        "customer.subscription.created",
        t - 1,
        subscription(SUBSCRIPTION, "active", "price_team", period_end),
    );
    deliver(&app, &created).await.assert_ok();

    assert_eq!(
        kept().await,
        (
            Some("team".to_owned()),
            Some("active".to_owned()),
            Some(ITEM.to_owned()),
            Some(at(period_end))
        ),
        "the item and the paid period from the subscription's event"
    );

    // The subscription's own events still keep their order.
    let past_due = event(
        "evt_PastDue",
        "customer.subscription.updated",
        t + 5,
        subscription(SUBSCRIPTION, "past_due", "price_team", period_end),
    );
    deliver(&app, &past_due).await.assert_ok();
    let stale = event(
        "evt_Stale",
        "customer.subscription.updated",
        t + 2,
        subscription(SUBSCRIPTION, "active", "price_team", period_end),
    );
    deliver(&app, &stale).await.assert_ok();
    assert_eq!(
        kept().await.1.as_deref(),
        Some("past_due"),
        "an older update changes nothing"
    );
}

#[laravel::test(app = billed)]
async fn a_plan_change_before_the_tenant_exists_only_updates_the_organization(app: Application) {
    let http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;

    deliver(
        &app,
        &event(
            "evt_A",
            "checkout.session.completed",
            now(),
            checkout_session(&team.organization, "team"),
        ),
    )
    .await
    .assert_ok();
    enforce(&app).await;

    assert_eq!(fresh(&team).await.plan.as_deref(), Some("team"));
    http.assert_nothing_sent();
}

#[laravel::test(app = billed)]
async fn a_subscription_moved_to_another_price_sets_that_plans_limits(app: Application) {
    let http = cache_server();
    let team = team_with_tenant().await;
    let period = now() + 30 * DAY;

    for (id, price, expected) in [
        ("evt_Up", "price_business", limits(500 * GIB, 5000 * GIB, 200, 400)),
        ("evt_Down", "price_small", limits(2 * GIB, 20 * GIB, 20, 40)),
    ] {
        deliver(
            &app,
            &event(
                id,
                "customer.subscription.updated",
                now(),
                subscription(SUBSCRIPTION, "active", price, period),
            ),
        )
        .await
        .assert_ok();
        assert_eq!(server_calls(&http).last(), Some(&quota(expected)), "{id}");
    }
    let organization = fresh(&team).await;
    assert_eq!(organization.plan.as_deref(), Some("small"));
    assert_eq!(
        organization.paid_until,
        Some(at(period)),
        "the period's end from the item"
    );
    assert_eq!(
        organization.stripe_subscription_item_id.as_deref(),
        Some(super::support::ITEM)
    );
}

#[laravel::test(app = billed)]
async fn a_failed_payment_starts_seven_days_of_grace_and_mails_owners_and_billing(app: Application) {
    let mail = mail::fake();
    let http = cache_server();
    let team = team_with_tenant().await;
    let failed_at = now() - 3600;

    // Delivered an hour late: the grace counts from the failure.
    deliver(
        &app,
        &event("evt_F", "invoice.payment_failed", failed_at, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();

    assert_eq!(fresh(&team).await.grace_ends_at, Some(at(failed_at + 7 * DAY)));
    mail.assert_queued_times::<NoticeMail>(2);
    for user in [&team.owner, &team.billing] {
        mail.assert_queued_where::<NoticeMail>(|queued| queued.has_to(&user.email));
    }
    mail.assert_queued_where::<NoticeMail>(|queued| {
        let notice = queued.mailable();
        notice.subject == "A payment of Example Works failed" && notice.body.contains("/billing")
    });
    assert!(
        server_calls(&http).iter().all(|call| call != &suspend()),
        "no suspension yet"
    );
}

#[laravel::test(app = billed)]
async fn paid_within_the_grace_nothing_is_suspended(app: Application) {
    let http = cache_server();
    let team = team_with_tenant().await;
    let failed_at = now();
    deliver(
        &app,
        &event("evt_F", "invoice.payment_failed", failed_at, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();

    deliver(
        &app,
        &event("evt_P", "invoice.paid", failed_at + 2 * DAY, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    app.travel_to(at(failed_at + 8 * DAY));
    enforce(&app).await;

    assert_eq!(fresh(&team).await.grace_ends_at, None);
    assert!(!server_calls(&http).contains(&suspend()));
    assert!(actions(&team).await.contains(&"billing.payment_recovered".to_owned()));
}

#[laravel::test(app = billed)]
async fn not_paid_the_daily_job_suspends_after_the_grace_and_a_later_payment_resumes(app: Application) {
    app.freeze_second();
    let http = cache_server();
    let suspension = recorded_suspension();
    let team = team_with_tenant().await;
    let failed_at = now();
    deliver(
        &app,
        &event("evt_F", "invoice.payment_failed", failed_at, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();

    app.travel_to(at(failed_at + 7 * DAY - 60));
    enforce(&app).await;
    assert!(!server_calls(&http).contains(&suspend()), "not before the grace ends");

    app.travel_to(at(failed_at + 7 * DAY + 60));
    enforce(&app).await;
    assert_eq!(server_calls(&http).iter().filter(|call| **call == suspend()).count(), 1);
    let organization = fresh(&team).await;
    assert_eq!(organization.billing_suspended_at, Some(suspension));
    assert_eq!(organization.status, OrganizationStatus::Active, "unpaid is not lapsed");
    enforce(&app).await;
    assert_eq!(
        server_calls(&http).iter().filter(|call| **call == suspend()).count(),
        1,
        "suspended once"
    );

    deliver(
        &app,
        &event("evt_P", "invoice.paid", failed_at + 9 * DAY, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    assert_eq!(server_calls(&http).last(), Some(&resume()));
    let organization = fresh(&team).await;
    assert_eq!(
        (organization.billing_suspended_at, organization.grace_ends_at),
        (None, None)
    );
    let actions = actions(&team).await;
    assert!(actions.contains(&"billing.suspended".to_owned()), "{actions:?}");
    assert!(actions.contains(&"billing.resumed".to_owned()), "{actions:?}");
}

#[laravel::test(app = billed)]
async fn a_deleted_subscription_suspends_at_the_end_of_the_paid_period_then_the_teardown_deletes(app: Application) {
    let http = cache_server();
    let suspension = recorded_suspension();
    let team = team_with_tenant().await;
    let period_end = now() + 10 * DAY;

    deliver(
        &app,
        &event(
            "evt_D",
            "customer.subscription.deleted",
            now(),
            subscription(SUBSCRIPTION, "canceled", "price_team", period_end),
        ),
    )
    .await
    .assert_ok();
    enforce(&app).await;
    assert!(!server_calls(&http).contains(&suspend()), "paid until the period's end");

    app.travel_to(at(period_end + 60));
    enforce(&app).await;
    assert!(server_calls(&http).contains(&suspend()));
    assert!(
        server_calls(&http).contains(&quota(limits(GIB, 10 * GIB, 10, 20))),
        "the default plan's limits"
    );
    let organization = fresh(&team).await;
    // The later of the server's suspension and the paid period's end, plus 31 days.
    let delete_after = at(period_end).max(suspension) + (31 * 24).hours();
    assert_eq!(
        (organization.status, organization.delete_after),
        (OrganizationStatus::Lapsed, Some(delete_after))
    );
    assert!(actions(&team).await.contains(&"organization.lapsed".to_owned()));
    // The account pages stay; the billing page says when the teardown comes.
    app.get(team.path("/billing"))
        .acting_as(&team.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("organization.lapsed", true)
        .equals("organization.delete_after", delete_after.as_second());
    drop(http);

    // The sweep deletes it at delete_after, as it deletes a deleting organization.
    let tenant = recorded_tenant();
    let swept = client::fake()
        .with(&tenant_url(&tenant), Recorded::load("tenant_delete.202").response())
        .prevent_stray_requests();
    app.travel_to(delete_after - 1.minutes());
    app.command("teardown:sweep").await.assert_successful();
    swept.assert_nothing_sent();
    app.travel_to(delete_after + 1.minutes());
    app.command("teardown:sweep").await.assert_successful();
    swept.assert_sent(|request| request.method().as_str() == "DELETE");
    assert!(team.fresh().await.is_none(), "the organization is gone");
}

#[laravel::test(app = billed)]
async fn a_new_subscription_stops_the_teardown_and_resumes_the_tenant(app: Application) {
    let http = cache_server();
    let team = team_with_tenant().await;
    let period_end = now() + DAY;
    deliver(
        &app,
        &event(
            "evt_D",
            "customer.subscription.deleted",
            now(),
            subscription(SUBSCRIPTION, "canceled", "price_team", period_end),
        ),
    )
    .await
    .assert_ok();
    app.travel_to(at(period_end + 60));
    enforce(&app).await;
    assert_eq!(fresh(&team).await.status, OrganizationStatus::Lapsed);

    let mut session = checkout_session(&team.organization, "business");
    session["subscription"] = json!(OTHER_SUBSCRIPTION);
    deliver(
        &app,
        &event("evt_New", "checkout.session.completed", period_end + 120, session),
    )
    .await
    .assert_ok();

    let organization = fresh(&team).await;
    assert_eq!(
        (
            organization.status,
            organization.delete_after,
            organization.billing_suspended_at,
            organization.stripe_subscription_id.as_deref(),
            organization.plan.as_deref(),
        ),
        (
            OrganizationStatus::Active,
            None,
            None,
            Some(OTHER_SUBSCRIPTION),
            Some("business")
        )
    );
    let calls = server_calls(&http);
    assert!(calls.contains(&resume()), "{calls:?}");
    assert_eq!(
        calls.iter().rev().find(|call| call.0 == "PUT"),
        Some(&quota(limits(500 * GIB, 5000 * GIB, 200, 400)))
    );
    assert!(
        actions(&team)
            .await
            .contains(&"organization.deletion_stopped".to_owned())
    );
}

#[laravel::test(app = billed_with_a_free_tier)]
async fn with_a_free_tier_an_ended_subscription_falls_back_to_it(app: Application) {
    let http = cache_server();
    let team = team_with_tenant().await;
    let period_end = now() + DAY;
    deliver(
        &app,
        &event(
            "evt_D",
            "customer.subscription.deleted",
            now(),
            subscription(SUBSCRIPTION, "canceled", "price_team", period_end),
        ),
    )
    .await
    .assert_ok();

    app.travel_to(at(period_end + 60));
    enforce(&app).await;

    assert!(!server_calls(&http).contains(&suspend()));
    assert_eq!(server_calls(&http).last(), Some(&quota(limits(GIB, 10 * GIB, 10, 20))));
    assert_eq!(fresh(&team).await.status, OrganizationStatus::Active);
}

#[laravel::test(app = billed)]
async fn an_older_subscription_event_changes_nothing(app: Application) {
    let _http = cache_server();
    let team = team_with_tenant().await;
    let t = now();
    let period = t + 30 * DAY;

    deliver(
        &app,
        &event(
            "evt_New",
            "customer.subscription.updated",
            t,
            subscription(SUBSCRIPTION, "active", "price_business", period),
        ),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event(
            "evt_Old",
            "customer.subscription.updated",
            t - 60,
            subscription(SUBSCRIPTION, "past_due", "price_small", period),
        ),
    )
    .await
    .assert_ok();

    let organization = fresh(&team).await;
    assert_eq!(
        (
            organization.plan.as_deref(),
            organization.subscription_status.as_deref()
        ),
        (Some("business"), Some("active"))
    );
}

#[laravel::test(app = billed)]
async fn a_cancelled_subscription_stays_cancelled_whatever_comes_after(app: Application) {
    let _http = cache_server();
    let team = team_with_tenant().await;
    let t = now();
    let period = t + 30 * DAY;

    deliver(
        &app,
        &event(
            "evt_Del",
            "customer.subscription.deleted",
            t,
            subscription(SUBSCRIPTION, "canceled", "price_team", period),
        ),
    )
    .await
    .assert_ok();
    // An update made before the cancellation, sent after it with a later time stamp of its own.
    deliver(
        &app,
        &event(
            "evt_Upd",
            "customer.subscription.updated",
            t + 1,
            subscription(SUBSCRIPTION, "active", "price_team", period),
        ),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event(
            "evt_Chk",
            "checkout.session.completed",
            t + 2,
            checkout_session(&team.organization, "team"),
        ),
    )
    .await
    .assert_ok();

    assert_eq!(fresh(&team).await.subscription_status.as_deref(), Some("canceled"));
}

#[laravel::test(app = billed)]
async fn a_late_event_of_a_replaced_subscription_changes_nothing(app: Application) {
    let _http = cache_server();
    let team = team_with_tenant().await;
    let t = now();
    let period = t + 30 * DAY;
    deliver(
        &app,
        &event(
            "evt_A",
            "customer.subscription.deleted",
            t - 120,
            subscription(SUBSCRIPTION, "canceled", "price_team", period),
        ),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event(
            "evt_B",
            "customer.subscription.created",
            t,
            subscription(OTHER_SUBSCRIPTION, "active", "price_business", period),
        ),
    )
    .await
    .assert_ok();

    deliver(
        &app,
        &event(
            "evt_LateA",
            "customer.subscription.updated",
            t - 300,
            subscription(SUBSCRIPTION, "active", "price_small", period),
        ),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event(
            "evt_LateDel",
            "customer.subscription.deleted",
            t + 60,
            subscription(SUBSCRIPTION, "canceled", "price_small", period),
        ),
    )
    .await
    .assert_ok();

    let organization = fresh(&team).await;
    assert_eq!(
        (
            organization.stripe_subscription_id.as_deref(),
            organization.subscription_status.as_deref(),
            organization.plan.as_deref()
        ),
        (Some(OTHER_SUBSCRIPTION), Some("active"), Some("business"))
    );
}

#[laravel::test(app = billed)]
async fn payments_and_failures_out_of_order(app: Application) {
    let _http = cache_server();
    let team = team_with_tenant().await;
    let t = now();

    // A failure older than the last payment starts no grace.
    deliver(&app, &event("evt_Paid", "invoice.paid", t, invoice(SUBSCRIPTION)))
        .await
        .assert_ok();
    deliver(
        &app,
        &event("evt_OldFail", "invoice.payment_failed", t - 60, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    assert_eq!(fresh(&team).await.grace_ends_at, None);

    // A payment older than the failure does not end its grace.
    deliver(
        &app,
        &event("evt_Fail", "invoice.payment_failed", t + 60, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event("evt_OldPaid", "invoice.paid", t + 30, invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    assert_eq!(fresh(&team).await.grace_ends_at, Some(at(t + 60 + 7 * DAY)));

    // An invoice of another subscription than the live one changes nothing.
    deliver(
        &app,
        &event(
            "evt_Sub",
            "customer.subscription.updated",
            t + 90,
            subscription(SUBSCRIPTION, "active", "price_team", t + 30 * DAY),
        ),
    )
    .await
    .assert_ok();
    deliver(
        &app,
        &event("evt_OtherPaid", "invoice.paid", t + 120, invoice(OTHER_SUBSCRIPTION)),
    )
    .await
    .assert_ok();
    assert!(fresh(&team).await.grace_ends_at.is_some());
}

#[laravel::test(app = billed)]
async fn an_event_of_no_organization_is_stored_and_changes_nothing(app: Application) {
    let http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", None).await;

    deliver(
        &app,
        &event("evt_Stranger", "invoice.payment_failed", now(), invoice(SUBSCRIPTION)),
    )
    .await
    .assert_ok();

    assert_eq!(fresh(&team).await.grace_ends_at, None);
    http.assert_nothing_sent();
    let organizations = Organization::query().count().await.expect("a count");
    assert_eq!(organizations, 1);
}
