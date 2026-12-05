//! `POST /hooks/stripe`: Stripe's signature is checked before anything is parsed or stored, each
//! event is stored once by its id, and an unknown type is stored and ignored.

use app::models::{AuditEntry, StripeEventRecord};
use laravel::http::client;
use laravel::mail;
use laravel::queue;
use laravel::testing::prelude::*;

use super::support::{
    CUSTOMER, SUBSCRIPTION, WEBHOOK_SECRET, billed, billed_live, billed_with_a_key_of_no_mode, checkout_session,
    deliver, event, fresh, hex_mac, invoice, now, post, self_hosted_with_stripe, signature, unbilled, with_customer,
};
use crate::hosted::Team;
use app::hosted::billing::rules::ReconcileBilling;
use app::hosted::notices::mail::NoticeMail;

async fn stored() -> u64 {
    StripeEventRecord::query().count().await.expect("a count")
}

#[laravel::test(app = billed)]
async fn every_unsigned_or_badly_signed_request_is_refused_before_anything_is_stored(app: Application) {
    app.freeze_second();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let body = event(
        "evt_Signed0001",
        "checkout.session.completed",
        now(),
        checkout_session(&team.organization, "team"),
    )
    .to_string();
    let t = now();
    let good = hex_mac(WEBHOOK_SECRET, t, &body);
    let changed = body.replace("\"team\"", "\"business\"");
    let cases: Vec<(&str, String, Option<String>)> = vec![
        ("no header", body.clone(), None),
        (
            "another secret",
            body.clone(),
            Some(signature("whsec_fake-another-secret-of-someone-else", t, &body)),
        ),
        ("a changed body", changed.clone(), Some(format!("t={t},v1={good}"))),
        (
            "five minutes and a second old",
            body.clone(),
            Some(signature(WEBHOOK_SECRET, t - 301, &body)),
        ),
        (
            "five minutes and a second ahead",
            body.clone(),
            Some(signature(WEBHOOK_SECRET, t + 301, &body)),
        ),
        (
            "the signature of another time",
            body.clone(),
            Some(format!("t={},v1={good}", t - 1)),
        ),
        ("no v1", body.clone(), Some(format!("t={t},v0={good}"))),
        ("no t", body.clone(), Some(format!("v1={good}"))),
        (
            "a t that is not a number",
            body.clone(),
            Some(format!("t=+{t},v1={good}")),
        ),
        (
            "uppercase hex",
            body.clone(),
            Some(format!("t={t},v1={}", good.to_uppercase())),
        ),
        ("a short v1", body.clone(), Some(format!("t={t},v1={}", &good[..62]))),
    ];

    for (case, body, header) in cases {
        let refused = post(&app, &body, header.as_deref()).await;
        assert_eq!(refused.status(), 400, "{case}");
        refused.assert_dont_see(WEBHOOK_SECRET);
        assert_eq!(stored().await, 0, "{case}: nothing is stored");
        assert_eq!(fresh(&team).await.plan, None, "{case}: nothing changed");
    }
}

#[laravel::test(app = billed)]
async fn a_signature_among_several_v1_values_is_enough(app: Application) {
    app.freeze_second();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let body = event(
        "evt_Rotated0001",
        "checkout.session.completed",
        now(),
        checkout_session(&team.organization, "team"),
    )
    .to_string();
    let t = now();
    let old_secret = hex_mac("whsec_fake-secret-before-the-roll", t, &body);
    // During a secret roll Stripe signs with both; the order is not fixed.
    let header = format!(
        "t={t},v1={old_secret},v0=ignored,v1={}",
        hex_mac(WEBHOOK_SECRET, t, &body)
    );

    post(&app, &body, Some(&header)).await.assert_ok();

    assert_eq!(stored().await, 1);
    assert_eq!(fresh(&team).await.plan.as_deref(), Some("team"));
    // Five minutes old is still within the tolerance.
    let late = event("evt_Late0001", "ping.unknown", now(), json!({})).to_string();
    post(&app, &late, Some(&signature(WEBHOOK_SECRET, now() - 300, &late)))
        .await
        .assert_ok();
}

#[laravel::test(app = unbilled)]
async fn without_the_webhook_secret_the_hook_answers_503_and_stores_nothing(app: Application) {
    let body = event("evt_NoSecret0001", "invoice.paid", now(), invoice(SUBSCRIPTION)).to_string();

    let refused = post(&app, &body, Some(&signature(WEBHOOK_SECRET, now(), &body))).await;

    refused.assert_status(503);
    assert_eq!(stored().await, 0);
}

/// The event as Stripe sends it in the other mode: the same, with `livemode` set.
fn in_mode(mut event: serde_json::Value, live: bool) -> serde_json::Value {
    event["livemode"] = json!(live);
    event
}

#[laravel::test(app = billed)]
async fn a_live_mode_event_is_refused_with_a_test_key_before_anything_is_stored(app: Application) {
    let queue = queue::fake();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let live = in_mode(
        event(
            "evt_LiveMode0001",
            "checkout.session.completed",
            now(),
            checkout_session(&team.organization, "team"),
        ),
        true,
    );

    deliver(&app, &live).await.assert_status(400);

    assert_eq!(stored().await, 0, "nothing is stored");
    assert_eq!(fresh(&team).await.plan, None, "nothing changed");
    queue.assert_nothing_pushed();
    let test_mode = in_mode(live, false);
    deliver(&app, &test_mode).await.assert_ok();
    assert_eq!(
        fresh(&team).await.plan.as_deref(),
        Some("team"),
        "the test-mode event is taken"
    );
}

#[laravel::test(app = billed_live)]
async fn a_test_mode_event_is_refused_with_a_live_key_before_anything_is_stored(app: Application) {
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let test_mode = event(
        "evt_TestMode0001",
        "checkout.session.completed",
        now(),
        checkout_session(&team.organization, "team"),
    );

    deliver(&app, &test_mode).await.assert_status(400);

    assert_eq!(stored().await, 0, "nothing is stored");
    assert_eq!(fresh(&team).await.plan, None, "nothing changed");
    deliver(&app, &in_mode(test_mode, true)).await.assert_ok();
    assert_eq!(
        fresh(&team).await.plan.as_deref(),
        Some("team"),
        "the live event is taken"
    );
}

#[laravel::test(app = billed_with_a_key_of_no_mode)]
async fn with_a_key_of_neither_mode_the_hook_answers_503_and_stores_nothing(app: Application) {
    for live in [false, true] {
        let body = in_mode(
            event("evt_NoMode0001", "invoice.paid", now(), invoice(SUBSCRIPTION)),
            live,
        );

        deliver(&app, &body).await.assert_status(503);
    }
    assert_eq!(stored().await, 0);
}

#[laravel::test(app = billed)]
async fn an_event_without_livemode_is_not_an_event(app: Application) {
    let mut body = event("evt_NoLivemode0001", "invoice.paid", now(), invoice(SUBSCRIPTION));
    body.as_object_mut().expect("an object").remove("livemode");

    deliver(&app, &body).await.assert_status(400);

    assert_eq!(stored().await, 0);
}

#[laravel::test(app = self_hosted_with_stripe)]
async fn self_hosted_the_hook_and_the_billing_pages_are_the_404_fallback(app: Application) {
    let body = event("evt_SelfHosted0001", "invoice.paid", now(), invoice(SUBSCRIPTION)).to_string();
    post(&app, &body, Some(&signature(WEBHOOK_SECRET, now(), &body)))
        .await
        .assert_status(404);
    let team = Team::new("Example Works", None).await;
    for path in ["/billing", "/billing/plan", "/billing/portal"] {
        app.get(team.path(path)).acting_as(&team.owner).await.assert_status(404);
        app.post(team.path(path))
            .acting_as(&team.owner)
            .await
            .assert_status(404);
    }
    assert_eq!(stored().await, 0);
}

#[laravel::test(app = billed)]
async fn a_replayed_event_does_nothing_more(app: Application) {
    let queue = queue::fake();
    let mail = mail::fake();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let failed = event("evt_Failed0001", "invoice.payment_failed", now(), invoice(SUBSCRIPTION));

    let first = deliver(&app, &failed).await;
    let again = deliver(&app, &failed).await;

    first.assert_ok().assert_json_path("new", true);
    again.assert_ok().assert_json_path("new", false);
    assert_eq!(stored().await, 1);
    mail.assert_queued_times::<NoticeMail>(2);
    queue.assert_pushed_times::<ReconcileBilling>(1);
    let failures = AuditEntry::query()
        .filter(AuditEntry::action.eq("billing.payment_failed"))
        .count()
        .await
        .expect("a count");
    assert_eq!(failures, 1);
}

#[laravel::test(app = billed)]
async fn an_unknown_type_is_stored_and_ignored(app: Application) {
    let queue = queue::fake();
    let http = client::fake().prevent_stray_requests();
    let team = Team::new("Example Works", None).await;
    with_customer(&team).await;
    let other = event(
        "evt_Other0001",
        "customer.updated",
        now(),
        json!({"id": CUSTOMER, "object": "customer"}),
    );

    deliver(&app, &other)
        .await
        .assert_ok()
        .assert_json_path("handled", false);

    let kept = StripeEventRecord::query().get().await.expect("a query");
    assert_eq!(
        kept.iter()
            .map(|event| (event.event_id.as_str(), event.kind.as_str(), event.organization_id))
            .collect::<Vec<_>>(),
        [("evt_Other0001", "customer.updated", None)]
    );
    queue.assert_nothing_pushed();
    http.assert_nothing_sent();
}

#[laravel::test(app = billed)]
async fn a_signed_body_that_is_not_an_event_is_refused_and_stores_nothing(app: Application) {
    for body in [
        "not json".to_owned(),
        json!({"events": []}).to_string(),
        json!({"id": "x_1", "type": "invoice.paid", "created": now(), "data": {"object": {}}}).to_string(),
        json!({"id": "evt_1", "type": "invoice.paid", "created": now(), "data": {}}).to_string(),
    ] {
        let refused = post(&app, &body, Some(&signature(WEBHOOK_SECRET, now(), &body))).await;
        assert_eq!(refused.status(), 400, "{body}");
    }
    assert_eq!(stored().await, 0);
}

#[laravel::test(app = billed)]
async fn the_hook_keeps_no_session(app: Application) {
    let body = event("evt_Cookie0001", "customer.updated", now(), json!({})).to_string();

    let answered = post(&app, &body, Some(&signature(WEBHOOK_SECRET, now(), &body))).await;

    answered.assert_ok();
    assert!(answered.headers().get("set-cookie").is_none(), "no cookie");
}
