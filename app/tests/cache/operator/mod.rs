//! The operator console: who may use it in each mode, each action's call to the cache server and
//! its audit, the deployer's commands, the operator's word over billing, the Stripe panel, and
//! that no page, prop, response or log line carries the operator token or the Stripe key.

mod access;
mod actions;
mod commands;
mod held_writes;
mod overrides;
mod paging;
mod stripe;

use app::models::{ConsoleAuditEntry, User};
use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::billing::support::{STRIPE_KEY, WEBHOOK_SECRET, plans};
use crate::hosted::{OPERATOR_SECRET, OPERATOR_TOKEN};
use crate::recorded::{Recorded, SERVER, context};

/// Every path of the console, with the method a browser uses on it.
pub fn console_paths() -> Vec<(&'static str, String)> {
    let tenant = context().tenant;
    vec![
        ("GET", "/console".to_owned()),
        ("GET", "/console?status=suspended".to_owned()),
        ("GET", format!("/console/tenants/{tenant}")),
        ("GET", "/console/health".to_owned()),
        ("POST", format!("/console/tenants/{tenant}/status")),
        ("PUT", format!("/console/tenants/{tenant}/quota")),
        ("DELETE", format!("/console/tenants/{tenant}/overrides/status")),
    ]
}

fn hosted_builder() -> laravel::foundation::ApplicationBuilder {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OPERATOR_CONSOLE", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .with_env("APP_URL", "https://app.example.test")
}

/// The hosted service with the console on, and no billing.
pub fn hosted_console() -> Application {
    hosted_builder().create()
}

/// The hosted service with the console and billing, with a default plan that is not free.
pub fn billed_console() -> Application {
    hosted_builder()
        .with_env("STRIPE_SECRET_KEY", STRIPE_KEY)
        .with_env("STRIPE_WEBHOOK_SECRET", WEBHOOK_SECRET)
        .with_env("BILLING_PLANS", plans(false))
        .create()
}

/// A self-hosted install with the console on, for the recorded tenant's admins.
pub fn self_hosted_console() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("OPERATOR_CONSOLE", "true")
        .with_env("OPERATOR_TENANT", context().tenant.as_str())
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

/// The hosted service and a self-hosted install with the console off.
pub fn hosted_without_console() -> Application {
    hosted_builder().with_env("OPERATOR_CONSOLE", "false").create()
}

pub fn self_hosted_without_console() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("OPERATOR_CONSOLE", "")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

/// An account with the operator role, a verified email and two-factor sign-in on.
pub async fn operator(email: &str) -> User {
    let user = create!(User::factory() { email: email }).await.expect("an account");
    update!(User::query().filter(User::id.eq(user.id)) {
        operator_since: Some(laravel::now()),
    })
    .await
    .expect("the role");

    crate::two_factor::turned_on(&user).await
}

pub fn by_operator(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {OPERATOR_TOKEN}"))
}

/// The tenant the status and limits recordings name.
pub fn recorded_tenant() -> String {
    crate::billing::support::recorded_tenant()
}

/// A cache server that answers the console's calls as the real one did: the tenant list, one
/// tenant (`read` names the recording, active or suspended), a suspension, a resume, new limits,
/// the month's usage and the health report. Any other call is refused.
pub fn admin_server(read: &'static str) -> HttpFake {
    admin_server_with(None, read)
}

/// The same, and `GET /v1/me` answered with `me` when given.
pub fn admin_server_with(me: Option<Recorded>, read: &'static str) -> HttpFake {
    let list = Recorded::load("tenants_list.200").response();
    let tenant = Recorded::load(read).response();
    let suspended = Recorded::load("tenant_suspend.200").response();
    let resumed = Recorded::load("tenant_resume.200").response();
    let quota = Recorded::load("tenant_quota.200").response();
    let usage = Recorded::load("usage.200").response();
    let health = Recorded::load("health.200").response();
    let handler = move |request: &Request| -> FakeHandler {
        let path = request.url()[SERVER.len()..].to_owned();
        let path = path.split('?').next().unwrap_or_default().to_owned();
        match (request.method().as_str(), path.as_str()) {
            ("GET", "/admin/v1/tenants") => list.clone().into(),
            ("GET", "/admin/v1/usage") => usage.clone().into(),
            ("GET", "/admin/v1/health") => health.clone().into(),
            ("GET", _) => tenant.clone().into(),
            ("PATCH", _) if request.data()["status"] == "suspended" => suspended.clone().into(),
            ("PATCH", _) if request.data()["status"] == "active" => resumed.clone().into(),
            ("PUT", path) if path.ends_with("/quota") => quota.clone().into(),
            _ => 400.into(),
        }
    };
    let fake = client::fake().with(&format!("{SERVER}/admin/v1/*"), handler);
    match me {
        Some(me) => fake.with(&me.url(), me.response()),
        None => fake,
    }
    .prevent_stray_requests()
}

/// What the app sent to `/admin/v1`: method, path without the query, and body.
pub fn admin_calls(http: &HttpFake) -> Vec<(String, String, Value)> {
    http.sent()
        .into_iter()
        .filter(|request| request.url().starts_with(&format!("{SERVER}/admin/v1/")))
        .map(|request| {
            let path = request.url()[SERVER.len()..]
                .split('?')
                .next()
                .unwrap_or_default()
                .to_owned();
            (request.method().as_str().to_owned(), path, request.data())
        })
        .collect()
}

/// The writes among them: what changed a tenant.
pub fn admin_writes(http: &HttpFake) -> Vec<(String, String, Value)> {
    admin_calls(http)
        .into_iter()
        .filter(|(method, _, _)| method != "GET")
        .collect()
}

pub async fn console_audit() -> Vec<ConsoleAuditEntry> {
    ConsoleAuditEntry::query()
        .order_by(ConsoleAuditEntry::id.asc())
        .get()
        .await
        .expect("a query")
}

/// The notice the last action flashed, read from `page` after `after`.
pub async fn notice_after(app: &Application, user: Option<&User>, page: &str, after: &TestResponse) -> String {
    let request = app.get(page).with_cookies_from(after);
    let shown = match user {
        Some(user) => request.acting_as(user).await,
        None => request.await,
    };
    shown.assert_ok();
    shown
        .assert_inertia()
        .page()
        .flash
        .get("notice")
        .map_or_else(String::new, |notice| {
            notice["message"].as_str().unwrap_or_default().to_owned()
        })
}

/// The leak rule: neither the operator token's secret nor the Stripe key is in `text`.
pub fn assert_no_secret(what: &str, text: &str) {
    assert!(
        OPERATOR_SECRET.len() >= 20,
        "the checked part of the token means a leak"
    );
    assert!(STRIPE_KEY.len() >= 20, "the checked key means a leak");
    assert!(!text.contains(OPERATOR_SECRET), "{what} carries the operator token");
    assert!(!text.contains(STRIPE_KEY), "{what} carries the Stripe key");
}
