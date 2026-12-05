//! The Stripe panel of the console's health page, against a fake Stripe that answers as Stripe
//! documents: its findings on the webhook endpoint (address, API version, events) and the customer
//! portal, a key without a read permission named and not failed, and no write to Stripe.

use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use super::{assert_no_secret, billed_console, hosted_console, operator};
use crate::billing::support::{STRIPE, STRIPE_KEY, by_stripe_key};
use crate::hosted::Logs;
use crate::recorded::{Recorded, SERVER};

const PINNED: &str = "2026-06-24.dahlia";
const HOOK: &str = "https://app.example.test/hooks/stripe";
const SIX: [&str; 6] = [
    "checkout.session.completed",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "invoice.paid",
    "invoice.payment_failed",
];

fn endpoint(url: &str, version: Option<&str>, events: &[&str]) -> Value {
    json!({
        "id": "we_TestEndpoint0001", "object": "webhook_endpoint", "url": url,
        "api_version": version, "enabled_events": events, "status": "enabled", "livemode": false,
    })
}

fn portal(plan_changes: bool, prices: &[&str]) -> Value {
    json!({
        "id": "bpc_TestPortal0001", "object": "billing_portal.configuration", "is_default": true,
        "features": {"subscription_update": {
            "enabled": plan_changes,
            "default_allowed_updates": ["price"],
            "products": [{"product": "prod_Test0001", "prices": prices}],
        }},
    })
}

fn list(items: Vec<Value>) -> Value {
    json!({"object": "list", "data": items, "has_more": false})
}

fn json_response(status: u16, body: &Value) -> client::FakeResponse {
    client::response()
        .status(status)
        .header("content-type", "application/json")
        .body(serde_json::to_vec(body).expect("JSON"))
}

/// Stripe's refusal of a restricted key without the permission; its message names the key, as
/// Stripe's does, and the app must not repeat it.
fn no_permission() -> client::FakeResponse {
    let (status, body) = no_permission_answer();
    json_response(status, &body)
}

fn no_permission_answer() -> (u16, Value) {
    (
        403,
        json!({"error": {"type": "invalid_request_error",
            "message": format!("The provided key '{STRIPE_KEY}' does not have the required permissions for this endpoint.")}}),
    )
}

/// Whether the request asks Stripe to expand the portal's products.
fn expands_products(request: &Request) -> bool {
    let url = request.url().replace("%5B", "[").replace("%5D", "]");
    url.contains("expand[]=data.features.subscription_update.products")
}

/// The portal's answer as Stripe gives it: a configuration's `products` are in it only when the
/// request expands them.
fn portal_answer(status: u16, body: &Value, request: &Request) -> client::FakeResponse {
    let mut body = body.clone();
    if !expands_products(request) {
        for configuration in body["data"].as_array_mut().into_iter().flatten() {
            if let Some(update) = configuration["features"]["subscription_update"].as_object_mut() {
                update.remove("products");
            }
        }
    }
    json_response(status, &body)
}

/// The cache server's health, and Stripe: the endpoints (with the account's `default` version on
/// a request that names none) and the portal's configuration (with its products on a request that
/// expands them).
fn world(endpoints: client::FakeResponse, portal: (u16, Value), default: &'static str) -> HttpFake {
    let listed = endpoints.clone();
    let stripe_endpoints = move |request: &Request| -> FakeHandler {
        match request.header("stripe-version") {
            Some(_) => listed.clone().into(),
            None => listed.clone().header("stripe-version", default).into(),
        }
    };
    let (status, portal) = portal;
    let stripe_portal = move |request: &Request| -> FakeHandler { portal_answer(status, &portal, request).into() };
    client::fake()
        .with(
            &format!("{SERVER}/admin/v1/health"),
            Recorded::load("health.200").response(),
        )
        .with(&format!("{STRIPE}/v1/webhook_endpoints*"), stripe_endpoints)
        .with(&format!("{STRIPE}/v1/billing_portal/configurations*"), stripe_portal)
        .prevent_stray_requests()
}

fn good_portal() -> (u16, Value) {
    (
        200,
        list(vec![portal(true, &["price_small", "price_team", "price_business"])]),
    )
}

async fn checks(app: &Application) -> (Value, String) {
    let user = operator("op@example.test").await;
    checks_as(app, &user).await
}

async fn checks_as(app: &Application, user: &app::models::User) -> (Value, String) {
    let page = app.get("/console/health").acting_as(user).await;
    page.assert_ok();
    let props = page.assert_inertia().page().props.clone();
    let found: serde_json::Map<String, Value> = props["stripe"]["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .map(|check| {
            (
                check["name"].as_str().expect("a name").to_owned(),
                json!({"state": check["state"], "message": check["message"]}),
            )
        })
        .collect();

    (Value::Object(found), page.text())
}

fn stripe_calls(http: &HttpFake) -> Vec<Request> {
    http.sent()
        .into_iter()
        .filter(|request| request.url().starts_with(STRIPE))
        .collect()
}

#[laravel::test(app = billed_console)]
async fn a_good_setup_passes_every_check_and_stripe_is_only_read(app: Application) {
    let (logs, _guard) = Logs::capture();
    let http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &SIX)])),
        good_portal(),
        PINNED,
    );

    let (found, text) = checks(&app).await;

    for name in [
        "endpoint",
        "endpoint_enabled",
        "api_version",
        "events",
        "portal",
        "portal_prices",
    ] {
        assert_eq!(found[name]["state"], "ok", "{name}: {}", found[name]);
    }
    let calls = stripe_calls(&http);
    assert_eq!(calls.len(), 3);
    assert!(
        calls.iter().all(|request| request.method().as_str() == "GET"),
        "no write to Stripe"
    );
    assert!(calls.iter().all(by_stripe_key));
    let pinned = calls
        .iter()
        .filter(|request| request.header("stripe-version") == Some(PINNED))
        .count();
    assert_eq!(pinned, 2, "every call but the default version's probe pins the version");
    assert_no_secret("the health page", &text);
    assert_no_secret("the log", &logs.text());
}

#[laravel::test(app = billed_console)]
async fn a_wrong_version_is_a_problem_and_a_missing_one_falls_to_the_accounts_default(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some("2025-03-31.basil"), &SIX)])),
        good_portal(),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["api_version"]["state"], "problem");
    assert!(
        found["api_version"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("2025-03-31.basil") && message.contains(PINNED)),
        "{}",
        found["api_version"]
    );
}

#[laravel::test(app = billed_console)]
async fn an_endpoint_without_a_version_sends_the_accounts_default(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, None, &SIX)])),
        good_portal(),
        "2025-03-31.basil",
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["api_version"]["state"], "problem", "{}", found["api_version"]);
    assert!(
        found["api_version"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("default"))
    );
}

#[laravel::test(app = billed_console)]
async fn a_missing_event_is_named(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &SIX[..5])])),
        good_portal(),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(
        found["events"],
        json!({"state": "problem", "message": "The endpoint does not enable invoice.payment_failed."})
    );
}

#[laravel::test(app = billed_console)]
async fn an_endpoint_that_enables_every_event_has_the_six(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &["*"])])),
        good_portal(),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["events"]["state"], "ok", "`*` enables every event");
}

#[laravel::test(app = billed_console)]
async fn an_endpoint_at_another_address_is_a_problem_that_names_it(app: Application) {
    let _http = world(
        json_response(
            200,
            &list(vec![endpoint(
                "https://old.example.test/hooks/stripe",
                Some(PINNED),
                &SIX,
            )]),
        ),
        good_portal(),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["endpoint"]["state"], "problem");
    assert_eq!(
        found["endpoint"]["message"],
        format!("No webhook endpoint points at {HOOK}. The endpoints point at: https://old.example.test/hooks/stripe.")
    );
    assert!(found.get("events").is_none(), "no endpoint, no check of its events");
}

#[laravel::test(app = billed_console)]
async fn a_key_without_a_read_permission_names_it_and_the_page_still_works(app: Application) {
    let (logs, _guard) = Logs::capture();
    let _http = world(no_permission(), no_permission_answer(), PINNED);

    let (found, text) = checks(&app).await;

    assert_eq!(
        found["endpoint"],
        json!({"state": "unknown", "message":
            "The Stripe key may not read the webhook endpoints: give the restricted key the permission \"Webhook Endpoints: Read\"."})
    );
    assert_eq!(
        found["portal"],
        json!({"state": "unknown", "message":
            "The Stripe key may not read the customer portal's configuration: give the restricted key the permission \"Customer portal: Read\"."})
    );
    assert_no_secret("the health page", &text);
    assert_no_secret("the log", &logs.text());
}

#[laravel::test(app = billed_console)]
async fn a_portal_without_plan_changes_is_a_problem(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &SIX)])),
        (200, list(vec![portal(false, &[])])),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["portal"]["state"], "problem");
    assert!(found.get("portal_prices").is_none());
}

#[laravel::test(app = billed_console)]
async fn a_portal_without_a_plans_price_is_a_problem(app: Application) {
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &SIX)])),
        (200, list(vec![portal(true, &["price_small"])])),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["portal"]["state"], "ok");
    assert_eq!(
        found["portal_prices"],
        json!({"state": "problem", "message": "The portal does not offer the prices price_team, price_business."})
    );
}

#[laravel::test(app = billed_console)]
async fn a_portal_whose_products_stripe_leaves_out_is_unknown_not_empty(app: Application) {
    let mut configuration = portal(true, &[]);
    configuration["features"]["subscription_update"]
        .as_object_mut()
        .expect("subscription_update")
        .remove("products");
    let _http = world(
        json_response(200, &list(vec![endpoint(HOOK, Some(PINNED), &SIX)])),
        (200, list(vec![configuration])),
        PINNED,
    );
    let (found, _) = checks(&app).await;
    assert_eq!(found["portal"]["state"], "ok");
    assert_eq!(found["portal_prices"]["state"], "unknown", "{}", found["portal_prices"]);
    assert_eq!(
        found["portal_prices"]["message"],
        "Stripe did not return the portal's products, so the prices it offers are not known."
    );
}

#[laravel::test(app = hosted_console)]
async fn without_billing_the_panel_reads_nothing_at_stripe(app: Application) {
    let http = world(no_permission(), no_permission_answer(), PINNED);
    let user = operator("op@example.test").await;

    app.get("/console/health")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("billing_configured", false)
        .equals("stripe", Value::Null);
    assert_eq!(stripe_calls(&http).len(), 0);
}
