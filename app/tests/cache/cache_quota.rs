//! A cache's own hard quota on its page: a tenant admin without a grant on the cache reads it, sets
//! it or lets the cache follow the tenant's quota, against answers recorded from a real cache server.

use laravel::http::client::Request;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::pages::{member_session, serve};
use crate::recorded::{Recorded, context};

const TOKEN: &str = "oxs_member_session_of_the_tenant_admin";
const TENANT_QUOTA: u64 = 53_687_091_200;

fn address() -> String {
    format!("/caches/{}", context().cache)
}

fn quota_path() -> String {
    format!("/v1/tenant/caches/{}/quota", context().cache)
}

/// `me.200` for a tenant admin who holds no scope on the recorded cache.
fn me_as_admin() -> Recorded {
    Recorded::load("me.200").with_body(|body| {
        body["tenant_admin"] = json!(true);
        body["caches"][0]["scopes"] = json!([]);
    })
}

/// The page of a tenant admin without a grant: the server's info answer to such an admin, and the
/// tenant's lists.
fn page_answers() -> Vec<Recorded> {
    let mut answers = vec![me_as_admin(), Recorded::load("cache_tenant_admin.200")];
    answers.extend(
        [
            "login_config.200",
            "owner_keys.200",
            "tenant_tokens.200",
            "tenant_users.200",
            "tenant_grants.200",
            "tenant_oidc_issuers.200",
            "tenant_oidc_policies.200",
        ]
        .map(Recorded::load),
    );
    answers
}

fn put_quota(request: &Request, own: Value) -> bool {
    request.method().as_str() == "PUT"
        && request.url().ends_with(&quota_path())
        && request.has_header("authorization", &format!("Bearer {TOKEN}"))
        && request.data() == json!({"hard_bytes": own})
}

fn assert_notice(page: &TestResponse, expected: Value) {
    page.assert_ok()
        .assert_inertia()
        .component("Cache")
        .flash("notice", expected);
}

#[laravel::test]
async fn a_tenant_admin_without_a_grant_sees_the_cache_and_that_it_follows_the_tenant(app: Application) {
    let http = serve(&page_answers());

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Cache")
        .equals("overview.status", "ready")
        .equals("overview.value.tenant_admin", true)
        .equals("overview.value.quota.hard_bytes", TENANT_QUOTA)
        .equals("overview.value.quota.own_hard_bytes", json!(null))
        .equals("cache_toml.status", "ready")
        .equals("vault", json!(null))
        .equals("join_requests", json!(null));
    http.assert_not_sent(|request: &Request| {
        request.url().contains("/vault") || request.url().contains("/join-requests")
    });
}

#[laravel::test]
async fn a_tenant_admin_gives_the_cache_its_own_limit_in_gib(app: Application) {
    let mut answers = page_answers();
    answers.push(Recorded::load("cache_quota.200"));
    let http = serve(&answers);

    let set = app
        .put(format!("{}/quota", address()))
        .with_session(member_session(TOKEN))
        .json(json!({"gib": " 10 "}))
        .await;
    let page = app.get(address()).with_cookies_from(&set).await;

    set.assert_redirect_to(address());
    http.assert_sent(|request| put_quota(request, json!(10_737_418_240_u64)));
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The cache has its own hard quota now. A change of the tenant's quota does not raise it."}),
    );
}

#[laravel::test]
async fn a_limit_above_the_tenants_is_refused_with_the_servers_words(app: Application) {
    let mut answers = page_answers();
    answers.push(Recorded::load("cache_quota.400"));
    let http = serve(&answers);

    let set = app
        .put(format!("{}/quota", address()))
        .with_session(member_session(TOKEN))
        .json(json!({"gib": "100"}))
        .await;
    let page = app.get(address()).with_cookies_from(&set).await;

    http.assert_sent(|request| put_quota(request, json!(107_374_182_400_u64)));
    assert_notice(
        &page,
        json!({"kind": "error", "message": format!(
            "The cache server refused it: hard_bytes may not exceed the tenant's hard quota of {TENANT_QUOTA} bytes."
        )}),
    );
}

#[laravel::test]
async fn a_member_who_is_no_tenant_admin_is_told_so(app: Application) {
    let mut answers = page_answers();
    answers.push(Recorded::load("cache_quota.403"));
    let _http = serve(&answers);

    let set = app
        .put(format!("{}/quota", address()))
        .with_session(member_session(TOKEN))
        .json(json!({"gib": "10"}))
        .await;
    let page = app.get(address()).with_cookies_from(&set).await;

    assert_notice(
        &page,
        json!({"kind": "error", "message": "This needs a tenant admin. Your account is not one."}),
    );
}

#[laravel::test]
async fn clearing_the_limit_lets_the_cache_follow_the_tenant_again(app: Application) {
    let mut answers = page_answers();
    answers.push(Recorded::load("cache_quota_clear.200"));
    let http = serve(&answers);

    let cleared = app
        .delete(format!("{}/quota", address()))
        .with_session(member_session(TOKEN))
        .await;
    let page = app.get(address()).with_cookies_from(&cleared).await;

    cleared.assert_redirect_to(address());
    http.assert_sent(|request| put_quota(request, json!(null)));
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The cache follows the tenant's hard quota again."}),
    );
}

#[laravel::test]
async fn a_size_that_is_not_gib_with_three_decimals_is_refused_before_any_call(app: Application) {
    for (gib, bytes) in [("0.5", 536_870_912_u64), ("1.25", 1_342_177_280)] {
        let http = serve(&[Recorded::load("cache_quota.200")]);
        app.put(format!("{}/quota", address()))
            .with_session(member_session(TOKEN))
            .json(json!({"gib": gib}))
            .await
            .assert_redirect_to(address());
        http.assert_sent(|request| put_quota(request, json!(bytes)));
    }
    for refused in ["", "0", "0.000", "-1", "1.2345", "1e3", "1.", ".5", "1048577", "abc"] {
        let http = serve(&page_answers());
        let set = app
            .put(format!("{}/quota", address()))
            .with_session(member_session(TOKEN))
            .json(json!({"gib": refused}))
            .await;
        set.assert_redirect_to(address());
        http.assert_not_sent(|request: &Request| request.url().ends_with(&quota_path()));
        let page = app.get(address()).with_cookies_from(&set).await;
        page.assert_inertia().flash(
            "notice.message",
            "Write the cache's own limit in GiB, greater than 0 and with at most three decimals, such as 50 or 0.5.",
        );
    }
}

/// Both quota writes of the page, as `(method, path)`.
fn quota_writes() -> [(&'static str, String); 2] {
    let path = format!("{}/quota", address());
    [("PUT", path.clone()), ("DELETE", path)]
}

#[laravel::test]
async fn a_quota_change_from_another_site_is_refused_and_no_call_is_made(app: Application) {
    let http = serve(&[]);

    for (method, path) in quota_writes() {
        let request = match method {
            "PUT" => app.put(&path),
            _ => app.delete(&path),
        };
        request
            .header("sec-fetch-site", "cross-site")
            .with_session(member_session(TOKEN))
            .json(json!({"gib": "10"}))
            .await
            .assert_status(419);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_guest_gets_401_for_a_quota_change_and_no_call_is_made(app: Application) {
    let http = serve(&[]);

    for (method, path) in quota_writes() {
        let request = match method {
            "PUT" => app.put(&path),
            _ => app.delete(&path),
        };
        request
            .header("accept", "application/json")
            .json(json!({"gib": "10"}))
            .await
            .assert_status(401);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_cache_the_server_does_not_know_is_the_apps_404(app: Application) {
    let mut missing = Recorded::load("cache.404");
    missing.method = "PUT".to_owned();
    missing.path = quota_path();

    for (method, path) in quota_writes() {
        let http = serve(std::slice::from_ref(&missing));
        let request = match method {
            "PUT" => app.put(&path),
            _ => app.delete(&path),
        };
        request
            .with_session(member_session(TOKEN))
            .json(json!({"gib": "10"}))
            .await
            .assert_not_found();
        http.assert_sent(|request| request.url().ends_with(&quota_path()));
    }
}
