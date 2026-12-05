//! What the billing tests share: a hosted app with Stripe's settings and plans, Stripe events
//! signed as Stripe signs them, and a fake Stripe and cache server that record what they were sent.

use app::models::Organization;
use hmac::{Hmac, KeyInit, Mac};
use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::hosted::{OPERATOR_TOKEN, Team};
use crate::recorded::{Recorded, SERVER};

/// The Stripe secret key of the tests. All of it is long enough to mean a leak.
pub const STRIPE_KEY: &str = "sk_test_fake-billing-tests-key-no-page-or-log-carries";
/// A live-mode Stripe secret key, for the mode check of the webhook.
pub const LIVE_STRIPE_KEY: &str = "sk_live_fake-billing-tests-live-key-no-page-carries";
/// The webhook endpoint's signing secret.
pub const WEBHOOK_SECRET: &str = "whsec_fake-billing-tests-signing-secret";
pub const STRIPE: &str = "https://api.stripe.com";
pub const CUSTOMER: &str = "cus_TestCustomer0001";
pub const SUBSCRIPTION: &str = "sub_TestSubscription0001";
pub const OTHER_SUBSCRIPTION: &str = "sub_TestSubscription0002";
pub const ITEM: &str = "si_TestItem0001";

pub const GIB: u64 = 1024 * 1024 * 1024;

/// The deployment's plans: a default plan without a price, and three paid ones.
pub fn plans(free: bool) -> String {
    json!([
        {"name": "starter", "title": "Starter", "free": free,
         "hard_bytes": GIB, "egress_bytes": 10 * GIB, "rate": 10, "burst": 20},
        {"name": "small", "title": "Small", "price": "price_small", "price_label": "5 USD a month",
         "hard_bytes": 2 * GIB, "egress_bytes": 20 * GIB, "rate": 20, "burst": 40},
        {"name": "team", "title": "Team", "price": "price_team", "price_label": "20 USD a month",
         "hard_bytes": 50 * GIB, "egress_bytes": 500 * GIB, "rate": 50, "burst": 100},
        {"name": "business", "title": "Business", "price": "price_business", "price_label": "100 USD a month",
         "hard_bytes": 500 * GIB, "egress_bytes": 5000 * GIB, "rate": 200, "burst": 400},
    ])
    .to_string()
}

fn configured(free: bool) -> laravel::foundation::ApplicationBuilder {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .with_env("STRIPE_SECRET_KEY", STRIPE_KEY)
        .with_env("STRIPE_WEBHOOK_SECRET", WEBHOOK_SECRET)
        .with_env("BILLING_PLANS", plans(free))
        .with_env("APP_URL", "https://app.example.test")
}

/// The hosted service with billing: an ended subscription suspends, then the teardown follows.
pub fn billed() -> Application {
    configured(false).create()
}

/// The same, with a free default plan: an ended subscription falls back to it.
pub fn billed_with_a_free_tier() -> Application {
    configured(true).create()
}

/// The same, with a live-mode secret key.
pub fn billed_live() -> Application {
    configured(false)
        .with_env("STRIPE_SECRET_KEY", LIVE_STRIPE_KEY)
        .create()
}

/// The same, with a secret key of neither mode.
pub fn billed_with_a_key_of_no_mode() -> Application {
    configured(false)
        .with_env("STRIPE_SECRET_KEY", "sk_billingTestsKeyOfNeitherMode0123456789")
        .create()
}

/// The hosted service without Stripe's settings.
pub fn unbilled() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

pub fn self_hosted_with_stripe() -> Application {
    configured(false).with_env("HOSTED", "false").create()
}

/// `t=…,v1=…`: Stripe's signature of `body` at `timestamp` under `secret`.
pub fn signature(secret: &str, timestamp: i64, body: &str) -> String {
    format!("t={timestamp},v1={}", hex_mac(secret, timestamp, body))
}

pub fn hex_mac(secret: &str, timestamp: i64, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("a key");
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// Posts `body` to the webhook with this `Stripe-Signature`, when given.
pub async fn post(app: &Application, body: &str, signature: Option<&str>) -> TestResponse {
    let mut request = app.post("/hooks/stripe").header("content-type", "application/json");
    if let Some(signature) = signature {
        request = request.header("stripe-signature", signature);
    }
    request.body(body.to_owned()).await
}

/// Posts the event signed now, as Stripe does.
pub async fn deliver(app: &Application, event: &Value) -> TestResponse {
    let body = event.to_string();
    post(app, &body, Some(&signature(WEBHOOK_SECRET, now(), &body))).await
}

/// One event as Stripe sends it, made at `created` (Unix seconds).
pub fn event(id: &str, kind: &str, created: i64, object: Value) -> Value {
    json!({
        "id": id,
        "object": "event",
        "api_version": "2025-03-31.basil",
        "created": created,
        "livemode": false,
        "pending_webhooks": 1,
        "type": kind,
        "data": { "object": object },
    })
}

/// A subscription in Stripe's newer shape: the period's end on its item.
pub fn subscription(id: &str, status: &str, price: &str, period_end: i64) -> Value {
    json!({
        "id": id,
        "object": "subscription",
        "customer": CUSTOMER,
        "status": status,
        "cancel_at_period_end": false,
        "ended_at": if status == "canceled" { json!(period_end) } else { Value::Null },
        "items": {"object": "list", "data": [{
            "id": ITEM,
            "object": "subscription_item",
            "current_period_end": period_end,
            "price": {"id": price, "object": "price"},
            "quantity": 1,
        }]},
        "metadata": {},
    })
}

/// An invoice of the subscription, in Stripe's newer shape.
pub fn invoice(subscription: &str) -> Value {
    json!({
        "id": "in_TestInvoice0001",
        "object": "invoice",
        "customer": CUSTOMER,
        "status": "open",
        "parent": {"type": "subscription_details", "subscription_details": {"subscription": subscription}},
    })
}

/// The Checkout session the app started, completed.
pub fn checkout_session(organization: &Organization, plan: &str) -> Value {
    json!({
        "id": "cs_test_Session0001",
        "object": "checkout.session",
        "mode": "subscription",
        "status": "complete",
        "payment_status": "paid",
        "customer": CUSTOMER,
        "client_reference_id": organization.public_id,
        "subscription": SUBSCRIPTION,
        "metadata": {"organization": organization.public_id, "plan": plan},
    })
}

/// The organization with its Stripe customer, as after its first Checkout.
pub async fn with_customer(team: &Team) {
    update!(Organization::query().filter(Organization::id.eq(team.organization.id)) {
        stripe_customer_id: Some(CUSTOMER.to_owned()),
    })
    .await
    .expect("the customer");
}

pub async fn fresh(team: &Team) -> Organization {
    team.fresh().await.expect("the organization")
}

pub fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).expect("a time")
}

/// The tenant the recordings name.
pub fn recorded_tenant() -> String {
    Recorded::load("tenant_suspend.200").body.expect("a body")["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

pub fn tenant_url(tenant: &str) -> String {
    format!("{SERVER}/admin/v1/tenants/{tenant}")
}

/// A fake cache server for the recorded tenant: a quota, a suspension and a resume, each answered
/// as the real server answered them; any other call is refused.
pub fn cache_server() -> HttpFake {
    let tenant = recorded_tenant();
    let quota = Recorded::load("tenant_quota.200").response();
    let suspended = Recorded::load("tenant_suspend.200").response();
    let resumed = Recorded::load("tenant_resume.200").response();
    let handler = move |request: &Request| -> FakeHandler {
        match (request.method().as_str(), request.url().ends_with("/quota")) {
            ("PUT", true) => quota.clone().into(),
            ("PATCH", false) if request.data()["status"] == "suspended" => suspended.clone().into(),
            ("PATCH", false) if request.data()["status"] == "active" => resumed.clone().into(),
            _ => 400.into(),
        }
    };
    client::fake()
        .with(&format!("{}*", tenant_url(&tenant)), handler)
        .prevent_stray_requests()
}

/// What the app sent the cache server: method, path after the tenant, and body.
pub fn server_calls(http: &HttpFake) -> Vec<(String, String, Value)> {
    let base = tenant_url(&recorded_tenant());
    http.sent()
        .into_iter()
        .filter(|request| request.url().starts_with(&base))
        .map(|request| {
            (
                request.method().as_str().to_owned(),
                request.url()[base.len()..].to_owned(),
                request.data(),
            )
        })
        .collect()
}

pub fn by_stripe_key(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {STRIPE_KEY}"))
}
