//! The owner routes, which the owner worker calls: each relays one call of the cache server with the
//! member's token, keeps the join request list out of every page, and refuses a change from
//! another site.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::pages::{member_session, refusal, serve};
use crate::recorded::{Recorded, SERVER, context};

const TOKEN: &str = "oxs_member_session_of_the_owner";
const NEW_KEY: &str = "5d2b8a9c4e1f30716b2a9d8c7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c0d9e8f";

fn owner_path(rest: &str) -> String {
    format!("/caches/{}/owner/{rest}", context().cache)
}

fn by_member(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {TOKEN}"))
}

/// A fake server that answers the cache's owner keys with `owner_keys.200` and their change with
/// 204, as the server does, and the cache with `cache` (roster version 0 when recorded).
fn owner_keys_server(cache: Recorded) -> HttpFake {
    let keys = Recorded::load("owner_keys.200");
    let url = keys.url();
    client::fake()
        .with(&cache.url(), cache.response())
        .with(&url, move |request: &Request| {
            if request.method().as_str() == "PUT" {
                client::response().status(204)
            } else {
                keys.response()
            }
        })
        .prevent_stray_requests()
}

#[laravel::test]
async fn the_worker_gets_the_join_requests_as_the_server_lists_them_with_their_id_tokens(app: Application) {
    let recorded = Recorded::load("join_requests.200");
    let http = serve(std::slice::from_ref(&recorded));

    let answer = app
        .get(owner_path("join-requests"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .await;

    answer
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_json_path("requests.0.id_token", "recorded.id-token.placeholder")
        .assert_json_path("requests.0.label", "bob");
    let listed: Value = serde_json::from_str(&answer.text()).expect("JSON");
    assert_eq!(
        listed,
        recorded.body.clone().expect("a body"),
        "the list is the server's, unchanged"
    );
    http.assert_sent(by_member);
}

#[laravel::test]
async fn a_browser_that_opens_an_owner_route_as_a_page_gets_nothing(app: Application) {
    let http = serve(&[Recorded::load("join_requests.200")]);

    for path in ["join-requests", "roster", "vault"] {
        app.get(owner_path(path))
            .header("accept", "text/html")
            .with_session(member_session(TOKEN))
            .await
            .assert_status(406)
            .assert_dont_see("recorded.id-token.placeholder");
    }
    app.get(owner_path("join-requests"))
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .with_session(member_session(TOKEN))
        .await
        .assert_status(406);
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_change_from_another_site_is_refused(app: Application) {
    let http = serve(&[]);
    let id = context().join_request;
    let changes = [
        ("PUT", owner_path("roster")),
        ("PUT", owner_path("vault")),
        ("POST", owner_path(&format!("join-requests/{id}/state"))),
        ("POST", owner_path("owner-keys")),
    ];

    for (method, path) in changes {
        let request = if method == "PUT" {
            app.put(&path)
        } else {
            app.post(&path)
        };
        request
            .header("sec-fetch-site", "cross-site")
            .header("accept", "application/json")
            .header("if-match", "\"v1\"")
            .with_session(member_session(TOKEN))
            .json(json!({"roster": "T1hSUw==", "version": 2, "vault": "dmF1bHQ=", "state": "approved", "key": NEW_KEY}))
            .await
            .assert_status(419);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_guest_gets_401_and_no_call_is_made(app: Application) {
    let http = serve(&[]);

    app.get(owner_path("vault"))
        .header("accept", "application/json")
        .await
        .assert_status(401);
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_401_from_the_server_ends_the_session(app: Application) {
    let _http = client::fake()
        .with(
            &format!("{SERVER}/v1/caches/{}/vault", context().cache),
            refusal(401, "unauthenticated"),
        )
        .prevent_stray_requests();

    app.get(owner_path("vault"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .await
        .assert_status(401)
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_member_without_the_scope_gets_the_servers_refusal(app: Application) {
    let _http = serve(&[Recorded::load("join_requests.403")]);

    app.get(owner_path("join-requests"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .await
        .assert_forbidden()
        .assert_json_path("message", "missing scope")
        .assert_session_has("member.token", TOKEN);
}

#[laravel::test]
async fn the_roster_is_read_and_published_under_if_match(app: Application) {
    let read = Recorded::load("roster.200");
    let published = Recorded::load("roster_put.204");
    let http = serve(&[read.clone(), published.clone()]);
    let encoded = STANDARD.encode(read.body_bytes());

    app.get(owner_path("roster"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_json_path("version", 1)
        .assert_json_path("roster", encoded.as_str());
    app.put(owner_path("roster"))
        .header("accept", "application/json")
        .header("if-match", "\"v1\"")
        .with_session(member_session(TOKEN))
        .json(json!({"roster": encoded}))
        .await
        .assert_status(204);

    http.assert_sent(|request| {
        published.matches(request)
            && by_member(request)
            && request.has_header("if-match", "\"v1\"")
            && request.body() == read.body_bytes().as_slice()
    });
}

#[laravel::test]
async fn a_roster_without_if_match_or_in_bad_base64_never_reaches_the_server(app: Application) {
    let http = serve(&[Recorded::load("roster_put.204")]);

    app.put(owner_path("roster"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"roster": "T1hSUw=="}))
        .await
        .assert_status(428);
    app.put(owner_path("roster"))
        .header("accept", "application/json")
        .header("if-match", "\"v1\"")
        .with_session(member_session(TOKEN))
        .json(json!({"roster": "not base64!"}))
        .await
        .assert_unprocessable();
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_stale_roster_version_answers_412_for_the_worker_to_read_again(app: Application) {
    let _http = serve(&[Recorded::load("roster_put.412")]);

    app.put(owner_path("roster"))
        .header("accept", "application/json")
        .header("if-match", "\"v1\"")
        .with_session(member_session(TOKEN))
        .json(json!({"roster": "T1hSUw=="}))
        .await
        .assert_status(412)
        .assert_json_path("message", "the version in If-Match is stale");
}

#[laravel::test]
async fn the_vault_is_read_and_stored_sealed(app: Application) {
    let read = Recorded::load("vault.200");
    let stored = Recorded::load("vault_put.200");
    let http = serve(&[read.clone(), stored.clone()]);
    let sealed = read.body.as_ref().expect("a body")["vault"].clone();

    app.get(owner_path("vault"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_json_path("version", 1)
        .assert_json_path("vault", sealed.clone());
    app.put(owner_path("vault"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"version": 1, "vault": sealed}))
        .await
        .assert_ok()
        .assert_json_path("version", 1);

    http.assert_sent(|request| {
        stored.matches(request) && by_member(request) && request.data() == json!({"version": 1, "vault": sealed})
    });
}

#[laravel::test]
async fn a_vault_version_the_server_does_not_expect_is_its_conflict(app: Application) {
    let _http = serve(&[Recorded::load("vault_put.409")]);

    app.put(owner_path("vault"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"version": 3, "vault": "dmF1bHQ="}))
        .await
        .assert_status(409)
        .assert_json_path("reason", "vault_version");
}

#[laravel::test]
async fn a_decision_is_approved_or_rejected_and_reaches_the_server_once(app: Application) {
    let decided = Recorded::load("join_decide.204");
    let http = serve(std::slice::from_ref(&decided));
    let path = owner_path(&format!("join-requests/{}/state", context().join_request));

    app.post(&path)
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"state": "pending"}))
        .await
        .assert_unprocessable();
    app.post(&path)
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"state": "approved"}))
        .await
        .assert_status(204);

    http.assert_sent_count(1);
    http.assert_sent(|request| decided.matches(request) && request.data() == json!({"state": "approved"}));
}

#[laravel::test]
async fn an_owner_key_is_added_to_a_cache_without_a_roster(app: Application) {
    let http = owner_keys_server(Recorded::load("cache.200"));

    app.post(owner_path("owner-keys"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"key": NEW_KEY}))
        .await
        .assert_status(204);

    let existing: Vec<Value> = Recorded::load("owner_keys.200").body.expect("a body")["owner_keys"]
        .as_array()
        .expect("keys")
        .clone();
    let mut expected = existing;
    expected.push(json!(NEW_KEY));
    http.assert_sent(|request| {
        request.method().as_str() == "PUT" && by_member(request) && request.data() == json!({"owner_keys": expected})
    });
}

#[laravel::test]
async fn a_cache_with_a_roster_takes_no_owner_key_from_the_browser(app: Application) {
    let cache = Recorded::load("cache.200").with_body(|body| body["roster_version"] = json!(1));
    let http = owner_keys_server(cache);

    app.post(owner_path("owner-keys"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"key": NEW_KEY}))
        .await
        .assert_status(409);
    app.post(owner_path("owner-keys"))
        .header("accept", "application/json")
        .with_session(member_session(TOKEN))
        .json(json!({"key": "not-a-key"}))
        .await
        .assert_unprocessable();

    assert!(
        http.sent().iter().all(|request| request.method().as_str() == "GET"),
        "no owner key changed"
    );
}

#[laravel::test]
async fn the_cache_page_carries_no_join_request_and_may_reach_the_sign_in_issuer(app: Application) {
    let me = Recorded::load("me.200").with_body(|body| {
        body["caches"][0]["scopes"] = json!(["read", "cache:admin"]);
    });
    let login = Recorded::load("login_config.200").with_body(|body| {
        body["token_endpoint_origin"] = json!("https://idp.test:8443");
        body["jwks_uri_origin"] = json!("https://keys.idp.test");
    });
    let _http = serve(&[
        me,
        Recorded::load("cache.200"),
        login,
        Recorded::load("vault.200"),
        Recorded::load("join_requests.200"),
    ]);
    let ctx = context();

    app.get(format!("/caches/{}", ctx.cache))
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_header_contains(
            "content-security-policy",
            "connect-src 'self' https://idp.test https://idp.test:8443 https://keys.idp.test;",
        )
        .assert_dont_see("recorded.id-token.placeholder")
        .assert_dont_see("oxabl-cache-member-")
        .assert_inertia()
        .equals("join_requests.value", 1)
        .equals("sign_in.value.issuer", ctx.issuer.as_str())
        .equals("sign_in.value.client_id", ctx.client_id.as_str())
        .equals("overview.value.tenant_admin", false)
        .has_count("reachable", 3);
}

#[laravel::test]
async fn a_visit_to_the_cache_page_from_another_page_is_a_full_page_load(app: Application) {
    let http = serve(&[]);
    let path = format!("/caches/{}", context().cache);

    app.get(&path)
        .with_session(member_session(TOKEN))
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", path.as_str());
    http.assert_nothing_sent();
}
