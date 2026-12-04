//! `POST /hooks/cache`: only a batch the server signed, within five minutes, is stored, each event
//! once. Everything else is refused before the body is parsed and before anything is written.

use app::hosted::notices::mail::NoticeMail;
use app::models::{CacheEvent, Notice};
use laravel::http::Method;
use laravel::mail;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

use crate::support::{
    PREVIOUS_SECRET, SECRET, TENANT, Team, UNKNOWN_TENANT, batch, deliver, event_id, hosted, hosted_while_rotating,
    hosted_with_a_short_secret, hosted_with_a_small_throttle, hosted_with_only_a_previous_secret,
    hosted_without_a_secret, join_request, now, post, self_hosted, signature,
};

async fn stored() -> u64 {
    CacheEvent::query().count().await.expect("a count")
}

async fn notices() -> u64 {
    Notice::query().count().await.expect("a count")
}

#[laravel::test(app = hosted)]
async fn a_batch_signed_with_the_secret_is_stored_and_answered_200(app: Application) {
    let mail = mail::fake();
    let team = Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, TENANT)]))
        .await
        .assert_ok()
        .assert_json(json!({"received": 1}));

    let event = CacheEvent::first_where(CacheEvent::event_id.eq(event_id(1)))
        .await
        .expect("a query")
        .expect("the event, by its id");
    assert_eq!(event.kind, "join_request.created");
    assert_eq!(event.tenant_id, TENANT);
    assert_eq!(event.organization_id, Some(team.organization.id));
    mail.assert_queued_times::<NoticeMail>(2);
}

#[laravel::test(app = hosted)]
async fn every_unsigned_or_badly_signed_request_is_refused_and_stores_nothing(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let body = batch(&[join_request(1, TENANT)]);
    let timestamp = now();
    let good = signature(SECRET, &timestamp, &body);
    let changed = body.replace("join_request.created", "join_request.created ");

    let refusals: Vec<(&str, String, Option<String>, Option<String>)> = vec![
        ("no headers", body.clone(), None, None),
        ("no signature", body.clone(), Some(timestamp.clone()), None),
        ("no timestamp", body.clone(), None, Some(good.clone())),
        (
            "another secret",
            body.clone(),
            Some(timestamp.clone()),
            Some(signature("another-secret-of-at-least-32-chars!", &timestamp, &body)),
        ),
        ("a changed body", changed, Some(timestamp.clone()), Some(good.clone())),
        (
            "another timestamp than the signed one",
            body.clone(),
            Some((timestamp.parse::<i64>().unwrap() + 1).to_string()),
            Some(good.clone()),
        ),
        (
            "uppercase hex",
            body.clone(),
            Some(timestamp.clone()),
            Some(good.to_uppercase().replace("V1=", "v1=")),
        ),
        (
            "another version",
            body.clone(),
            Some(timestamp.clone()),
            Some(good.replace("v1=", "v2=")),
        ),
        (
            "no version",
            body.clone(),
            Some(timestamp.clone()),
            Some(good.trim_start_matches("v1=").to_owned()),
        ),
        (
            "a cut signature",
            body.clone(),
            Some(timestamp.clone()),
            Some(good[..good.len() - 2].to_owned()),
        ),
        (
            "a signed timestamp with a sign",
            body.clone(),
            Some(format!("+{timestamp}")),
            Some(signature(SECRET, &format!("+{timestamp}"), &body)),
        ),
    ];
    for (what, body, timestamp, signature) in refusals {
        let response = post(&app, &body, timestamp.as_deref(), signature.as_deref()).await;
        assert_eq!(response.status(), 401, "{what}");
        assert!(
            !response.text().contains(SECRET),
            "{what}: the answer never names the secret"
        );
    }

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn a_timestamp_more_than_five_minutes_away_is_refused_either_way(app: Application) {
    let _mail = mail::fake();
    Team::new(TENANT).await;
    app.freeze_second();
    let body = batch(&[join_request(1, TENANT)]);
    let now: i64 = now().parse().expect("seconds");

    for (what, at, status) in [
        ("five minutes and a second old", now - 301, 401),
        ("five minutes and a second ahead", now + 301, 401),
        ("an hour old", now - 3600, 401),
        ("five minutes old", now - 300, 200),
    ] {
        let timestamp = at.to_string();
        let response = post(
            &app,
            &body,
            Some(&timestamp),
            Some(&signature(SECRET, &timestamp, &body)),
        )
        .await;
        assert_eq!(response.status(), status, "{what}");
        if status != 200 {
            assert_eq!(stored().await, 0, "{what} stores nothing");
        }
    }
}

#[laravel::test(app = hosted)]
async fn a_captured_request_replayed_later_is_refused(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let body = batch(&[join_request(1, TENANT)]);
    let timestamp = now();
    let signed = signature(SECRET, &timestamp, &body);

    app.travel(6.minutes());
    post(&app, &body, Some(&timestamp), Some(&signed))
        .await
        .assert_status(401);

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn a_body_over_the_limit_is_refused_before_it_is_read(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let padding = "x".repeat(300 * 1024);
    let body = batch(&[join_request(1, TENANT), json!({"padding": padding})]);

    let response = deliver(&app, &body).await;

    assert_eq!(response.status(), 413);
    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn a_signed_body_that_is_not_a_batch_is_a_400_and_stores_nothing(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let mut no_id = join_request(2, TENANT);
    no_id["id"] = json!("not-an-event-id");

    for body in [
        "not json".to_owned(),
        json!({"events": "none"}).to_string(),
        batch(&[join_request(1, TENANT), no_id]),
        batch(&[json!({"id": event_id(3), "kind": "", "tenant": TENANT, "created_at": 1, "data": {}})]),
    ] {
        deliver(&app, &body).await.assert_status(400);
    }

    assert_eq!(stored().await, 0, "a batch is stored whole or not at all");
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn the_same_event_twice_is_stored_once_and_mailed_once(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();
    // The server sends it again in a later batch when it lost the first answer.
    deliver(&app, &batch(&[join_request(1, TENANT), join_request(2, TENANT)]))
        .await
        .assert_ok();
    deliver(&app, &batch(&[join_request(1, TENANT)])).await.assert_ok();

    assert_eq!(stored().await, 2);
    assert_eq!(notices().await, 4, "two events, each to the owner and the admin");
    mail.assert_queued_times::<NoticeMail>(4);
}

#[laravel::test(app = hosted)]
async fn an_event_for_a_tenant_no_organization_owns_is_stored_and_mails_nobody(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, UNKNOWN_TENANT)]))
        .await
        .assert_ok();

    let event = CacheEvent::first_where(CacheEvent::event_id.eq(event_id(1)))
        .await
        .expect("a query")
        .expect("the event");
    assert_eq!(event.organization_id, None);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn an_event_of_a_kind_the_app_does_not_know_is_stored_and_mails_nobody(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let mut later = join_request(1, TENANT);
    later["kind"] = json!("cache.renamed");

    deliver(&app, &batch(&[later])).await.assert_ok();

    assert_eq!(stored().await, 1);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted_without_a_secret)]
async fn without_the_secret_the_hook_answers_503_and_stores_nothing(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;

    deliver(&app, &batch(&[join_request(1, TENANT)]))
        .await
        .assert_status(503);

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted_with_a_short_secret)]
async fn a_secret_shorter_than_the_server_allows_counts_as_none(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let body = batch(&[join_request(1, TENANT)]);
    let timestamp = now();

    post(
        &app,
        &body,
        Some(&timestamp),
        Some(&signature("short-secret", &timestamp, &body)),
    )
    .await
    .assert_status(503);

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted_while_rotating)]
async fn during_a_rotation_the_previous_secret_also_signs(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;

    for (n, secret) in [(1, SECRET), (2, PREVIOUS_SECRET)] {
        let body = batch(&[join_request(n, TENANT)]);
        let timestamp = now();
        post(
            &app,
            &body,
            Some(&timestamp),
            Some(&signature(secret, &timestamp, &body)),
        )
        .await
        .assert_ok();
    }
    let body = batch(&[join_request(3, TENANT)]);
    let timestamp = now();
    post(
        &app,
        &body,
        Some(&timestamp),
        Some(&signature(
            "a-third-secret-that-is-at-least-32-chars",
            &timestamp,
            &body,
        )),
    )
    .await
    .assert_status(401);

    assert_eq!(stored().await, 2);
    mail.assert_queued_times::<NoticeMail>(4);
}

#[laravel::test(app = hosted_with_only_a_previous_secret)]
async fn a_previous_secret_alone_does_not_set_up_the_hook(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let body = batch(&[join_request(1, TENANT)]);
    let timestamp = now();

    post(
        &app,
        &body,
        Some(&timestamp),
        Some(&signature(PREVIOUS_SECRET, &timestamp, &body)),
    )
    .await
    .assert_status(503);

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}

#[laravel::test(app = hosted_without_a_secret)]
async fn without_the_secret_the_rest_of_the_service_works(app: Application) {
    let team = Team::new(TENANT).await;

    app.get(team.path("/notices")).acting_as(&team.owner).await.assert_ok();
    app.get("/log-in").await.assert_ok();
}

#[laravel::test(app = self_hosted)]
async fn self_hosted_the_hook_is_the_404_fallback(app: Application) {
    for method in [Method::GET, Method::POST, Method::PUT, Method::DELETE] {
        let response = app.request(method.clone(), "/hooks/cache").await;
        assert_eq!(response.status(), 404, "{method}");
    }
    deliver(&app, &batch(&[join_request(1, TENANT)]))
        .await
        .assert_status(404);
    assert_eq!(stored().await, 0);
}

#[laravel::test(app = hosted)]
async fn the_hook_needs_no_session_and_sets_no_cookie(app: Application) {
    let _mail = mail::fake();
    Team::new(TENANT).await;

    let response = deliver(&app, &batch(&[join_request(1, TENANT)])).await;

    response.assert_ok();
    assert!(response.headers().get("set-cookie").is_none(), "no session cookie");
}

#[laravel::test(app = hosted_with_a_small_throttle)]
async fn the_hook_is_throttled_for_each_address(app: Application) {
    let mail = mail::fake();
    Team::new(TENANT).await;
    let body = batch(&[join_request(1, TENANT)]);

    for _ in 0..3 {
        post(&app, &body, None, None).await.assert_status(401);
    }
    deliver(&app, &body).await.assert_status(429);

    assert_eq!(stored().await, 0);
    mail.assert_nothing_sent();
}
