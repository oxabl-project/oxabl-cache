//! The caches page from the cache server, and the member session that guards it.

use laravel::http::client::Request;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::pages::{answer, member_session, refusal, serve};
use crate::recorded::{Recorded, SERVER, context};

const TOKEN: &str = "oxs_member_session_of_the_page";
const PUBLIC: &str = "https://cache.example.com";

/// The app calls the server at an internal address and gives people's clients another one.
fn public_address() -> Application {
    app::testing::configure()
        .with_env("CACHE_SERVER_PUBLIC_URL", PUBLIC)
        .create()
}

/// No address for people's clients: what the app has when neither `CACHE_SERVER_PUBLIC_URL`
/// nor `CACHE_SERVER_URL` is set. The app still needs an address to call, so the test keeps
/// `CACHE_SERVER_URL` for the calls and clears the public one after the environment is read.
fn no_public_address() -> Application {
    app::testing::configure()
        .with_config(|config, _| {
            config
                .section_mut::<app::config::mode::AppMode>()
                .cache_server_public_url = None;
        })
        .create()
}

fn by_member(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {TOKEN}"))
}

/// `me.200`, as a tenant admin who owns the recorded cache.
fn me_as_owner_and_admin() -> Recorded {
    Recorded::load("me.200").with_body(|body| {
        body["tenant_admin"] = json!(true);
        body["caches"][0]["scopes"] = json!(["read", "cache:admin"]);
    })
}

#[laravel::test]
async fn a_guest_goes_to_sign_in_with_the_tenant_of_the_address(app: Application) {
    let http = serve(&[]);
    let tenant = context().tenant;

    app.get("/caches").await.assert_redirect_to("/sign-in");
    app.get(format!("/caches?tenant={tenant}"))
        .await
        .assert_redirect_to(format!("/sign-in?tenant={tenant}"));
    app.get(format!("/caches?tenant={tenant}"))
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", &format!("/sign-in?tenant={tenant}"));
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_member_sees_its_caches(app: Application) {
    let http = serve(&[Recorded::load("me.200")]);

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches")
        .equals("signed_in", true)
        .equals("list.status", "ready")
        .equals("list.value.tenant", context().tenant.as_str())
        .equals("list.value.tenant_admin", false)
        .equals("list.value.caches.0.id", context().cache.as_str())
        .equals("list.value.caches.0.display_name", "codebase")
        .equals("list.value.caches.0.scopes", json!(["read"]))
        .equals("list.value.caches.0.quota.hard_bytes", 21_474_836_480_u64)
        .equals("admin", json!(null))
        .equals("pending", json!({}));
    http.assert_sent_count(1);
    http.assert_sent(by_member);
}

#[laravel::test(app = public_address)]
async fn the_commands_name_the_public_address_and_not_the_one_the_app_calls(app: Application) {
    let http = serve(&[Recorded::load("me.200")]);
    assert_ne!(PUBLIC, SERVER, "the test needs two addresses");

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("list.value.server", PUBLIC);
    http.assert_sent(|request: &Request| request.url().starts_with(SERVER));
}

#[laravel::test(app = no_public_address)]
async fn with_no_public_address_the_commands_name_none(app: Application) {
    let _http = serve(&[Recorded::load("me.200")]);

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("list.value.server", json!(null));
}

#[laravel::test]
async fn a_tenant_admin_sees_the_admin_columns_and_the_pending_requests_of_its_caches(app: Application) {
    let http = serve(&[
        me_as_owner_and_admin(),
        Recorded::load("tenant_caches.200"),
        Recorded::load("join_requests.200"),
    ]);
    let cache = context().cache;

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_dont_see("recorded.id-token.placeholder")
        .assert_inertia()
        .equals("list.value.tenant_admin", true)
        .equals("admin.status", "ready")
        .equals(&format!("admin.value.{cache}.retention_days"), 30)
        .equals(&format!("pending.{cache}"), 1);
    http.assert_sent_count(3);
    assert!(
        http.sent().iter().all(by_member),
        "every call carries the member's token"
    );
}

#[laravel::test]
async fn a_failed_panel_carries_its_message_and_the_others_render(app: Application) {
    let _http = serve(&[
        me_as_owner_and_admin(),
        Recorded::load("tenant_caches.403"),
        Recorded::load("join_requests.403"),
    ]);

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("list.status", "ready")
        .equals("admin.status", "failed")
        .satisfies("admin.message", |message: String| {
            message.starts_with("the cache server answered 403")
        })
        .equals("pending", json!({}));
}

#[laravel::test]
async fn a_server_that_cannot_list_leaves_the_list_panel_with_its_message(app: Application) {
    let _http = answer("/v1/me", refusal(503, "unavailable"));

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_session_present("member")
        .assert_inertia()
        .equals("signed_in", true)
        .equals("list.status", "failed")
        .equals("list.message", "the cache server answered 503: unavailable");
}

#[laravel::test]
async fn the_pending_counts_take_at_most_32_calls(app: Application) {
    let owned: Vec<Value> = (0..40)
        .map(|index| {
            json!({
                "id": format!("c_{index:0>26}"),
                "display_name": format!("cache {index}"),
                "scopes": ["cache:admin"],
                "epoch": 0,
                "roster_version": 0,
                "quota": {"hard_bytes": 0, "own_hard_bytes": null, "live_bytes": 0, "pending_bytes": 0, "stored_bytes": 0, "reclaimable_bytes": 0},
            })
        })
        .collect();
    let me = Recorded::load("me.200").with_body(|body| body["caches"] = json!(owned));
    let http = laravel::http::client::fake()
        .with(&me.url(), me.response())
        .with(&format!("{SERVER}/v1/caches/*/join-requests"), json!({"requests": []}))
        .prevent_stray_requests();

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("pending", 32);
    http.assert_sent_count(1 + 32);
}

#[laravel::test]
async fn a_401_from_the_server_drops_the_session(app: Application) {
    let http = serve(&[Recorded::load("me.401")]);
    let tenant = context().tenant;

    let refused = app.get("/caches").with_session(member_session(TOKEN)).await;

    refused
        .assert_redirect_to(format!("/sign-in?tenant={tenant}&reason=expired"))
        .assert_session_missing("member");
    app.get("/caches")
        .with_cookies_from(&refused)
        .await
        .assert_redirect_to("/sign-in");
    http.assert_sent_count(1);
}

#[laravel::test]
async fn a_401_on_a_pending_count_drops_the_session_too(app: Application) {
    let _http = laravel::http::client::fake()
        .with(&me_as_owner_and_admin().url(), me_as_owner_and_admin().response())
        .with(
            &Recorded::load("tenant_caches.200").url(),
            Recorded::load("tenant_caches.200").response(),
        )
        .with(
            &format!("{SERVER}/v1/caches/*/join-requests"),
            refusal(401, "unauthenticated"),
        )
        .prevent_stray_requests();

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await
        .assert_status(409)
        .assert_header_contains("x-inertia-location", "reason=expired")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_session_past_its_expiry_is_dropped_without_a_call_to_the_server(app: Application) {
    let http = serve(&[]);
    let mut session = member_session(TOKEN);
    session["member"]["expires_at"] = json!(laravel::now().timestamp().as_second() - 1);

    app.get("/caches")
        .with_session(session)
        .await
        .assert_redirect_contains("reason=expired")
        .assert_session_missing("member");
    http.assert_nothing_sent();
}
