//! Signing a member in through the tenant's identity provider: the page, the pending sign-in and
//! the callback, against answers recorded from a real cache server.

use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

use crate::pages::{ISSUED_TOKEN, answer, id_token, refusal, serve};
use crate::recorded::{Recorded, context};

fn login_config() -> Recorded {
    Recorded::load("login_config.200")
}

fn sign_in_url() -> String {
    format!("/sign-in?tenant={}", context().tenant)
}

#[laravel::test]
async fn the_sign_in_page_is_ready_and_may_reach_the_issuer(app: Application) {
    let http = serve(&[login_config()]);

    app.get(sign_in_url())
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;")
        .assert_session_missing("pending_sign_in")
        .assert_session_missing("member")
        .assert_inertia()
        .component("SignIn")
        .equals("state", "ready")
        .equals("tenant", context().tenant.as_str())
        .equals("reason", json!(null));
    http.assert_sent_count(1);
}

#[laravel::test]
async fn the_sign_in_pages_may_reach_a_token_endpoint_and_key_set_on_other_origins(app: Application) {
    let config = login_config().with_body(|body| {
        body["token_endpoint_origin"] = json!("https://idp.test:8443");
        body["jwks_uri_origin"] = json!("https://keys.idp.test");
    });
    let _http = serve(&[config]);
    let policy = "connect-src 'self' https://idp.test https://idp.test:8443 https://keys.idp.test;";

    app.get(sign_in_url())
        .await
        .assert_header_contains("content-security-policy", policy);
    let (started, _state, _nonce) = start(&app).await;
    app.get("/sign-in/callback")
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", policy);
}

#[laravel::test]
async fn an_issuer_whose_endpoints_the_server_could_not_read_is_reachable_alone(app: Application) {
    let config = login_config().with_body(|body| {
        body["token_endpoint_origin"] = json!(null);
        body["jwks_uri_origin"] = json!(null);
    });
    let _http = serve(&[config]);

    app.get(sign_in_url())
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;");
}

#[laravel::test]
async fn a_tenant_without_sign_in_shows_that_it_is_not_set_up(app: Application) {
    let _http = serve(&[Recorded::load("login_config.404")]);

    app.get(sign_in_url())
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self';")
        .assert_inertia()
        .component("SignIn")
        .equals("state", "not_set_up");
}

#[laravel::test]
async fn a_server_that_needs_the_tenant_says_so(app: Application) {
    let _http = answer("/v1/auth/login-config", refusal(400, "bad_request"));

    app.get("/sign-in")
        .await
        .assert_ok()
        .assert_inertia()
        .component("SignIn")
        .equals("state", "tenant_needed");
}

#[laravel::test]
async fn a_malformed_tenant_never_reaches_the_server(app: Application) {
    let http = serve(&[]);

    app.get("/sign-in?tenant=oops")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("state", "failed")
        .equals("detail", "The tenant in the address is not a tenant id.");
    http.assert_nothing_sent();
}

#[laravel::test]
async fn the_page_says_why_the_member_came_back(app: Application) {
    let _http = serve(&[login_config()]);

    app.get(format!("{}&reason=expired", sign_in_url()))
        .await
        .assert_inertia()
        .equals("reason", "expired");
    app.get(format!("{}&reason=signedout", sign_in_url()))
        .await
        .assert_inertia()
        .equals("reason", "signedout");
    app.get(format!("{}&reason=%3Cb%3Emade-up", sign_in_url()))
        .await
        .assert_inertia()
        .equals("reason", json!(null));
}

#[laravel::test]
async fn starting_keeps_a_pending_sign_in_and_tells_the_browser_where_to_go(app: Application) {
    let _http = serve(&[login_config()]);

    let started = app
        .post("/sign-in/start")
        .json(json!({"tenant": context().tenant}))
        .await;

    started
        .assert_ok()
        .assert_json_path("issuer", "https://idp.test/people")
        .assert_json_path("client_id", context().client_id)
        .assert_json_path("scopes", json!(["openid", "profile", "email"]));
    let body = started.json();
    let state = body["state"].as_str().expect("a state");
    let nonce = body["nonce"].as_str().expect("a nonce");
    assert!(state.len() >= 32 && nonce.len() >= 32 && state != nonce, "{body}");
    started
        .assert_session_has("pending_sign_in.state", state)
        .assert_session_has("pending_sign_in.nonce", nonce)
        .assert_session_has("pending_sign_in.tenant", context().tenant.as_str())
        .assert_session_has("pending_sign_in.issuer", "https://idp.test/people")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_post_from_another_site_is_refused(app: Application) {
    let http = serve(&[login_config()]);

    for path in ["/sign-in/start", "/sign-in/callback"] {
        app.post(path)
            .header("sec-fetch-site", "cross-site")
            .json(json!({"tenant": context().tenant, "state": "s", "id_token": "a.b.c"}))
            .await
            .assert_status(419);
    }
    app.delete("/session")
        .header("sec-fetch-site", "cross-site")
        .with_session(crate::pages::member_session("oxs_member"))
        .await
        .assert_status(419)
        .assert_session_present("member");
    http.assert_nothing_sent();
}

/// Starts a sign-in and returns the start response with the `state` and `nonce` it issued.
async fn start(app: &Application) -> (TestResponse, String, String) {
    let started = app
        .post("/sign-in/start")
        .json(json!({"tenant": context().tenant}))
        .await;
    let body = started.json();
    let state = body["state"].as_str().expect("a state").to_owned();
    let nonce = body["nonce"].as_str().expect("a nonce").to_owned();

    (started, state, nonce)
}

#[laravel::test]
async fn the_callback_exchanges_the_id_token_and_keeps_the_session(app: Application) {
    let exchange = Recorded::load("exchange.200");
    let http = serve(&[login_config(), exchange.clone(), Recorded::load("me.200")]);
    let (started, state, nonce) = start(&app).await;
    let token = id_token(&nonce);

    let finished = app
        .post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;

    finished
        .assert_ok()
        .assert_exact_json(json!({"location": "/caches"}))
        .assert_session_missing("pending_sign_in")
        .assert_session_has("member.tenant", context().tenant.as_str());
    http.assert_sent(|request| {
        exchange.matches(request) && request.data() == json!({"tenant": context().tenant, "id_token": token})
    });
    let cookie = app.config().session.cookie.clone();
    let session_cookie = |response: &TestResponse| response.cookie(&cookie);
    assert_ne!(
        session_cookie(&started),
        session_cookie(&finished),
        "the session id changes at sign-in"
    );

    app.get("/caches")
        .with_cookies_from(&finished)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches");
    http.assert_sent(|request| {
        request.url().ends_with("/v1/me") && request.has_header("authorization", &format!("Bearer {ISSUED_TOKEN}"))
    });
}

#[laravel::test]
async fn a_recorded_sign_in_gives_the_same_result_on_any_later_day(app: Application) {
    for later in [30.days(), 400.days()] {
        app.travel(later);
        let _http = serve(&[login_config(), Recorded::load("exchange.200"), Recorded::load("me.200")]);
        let (started, state, nonce) = start(&app).await;

        let finished = app
            .post("/sign-in/callback")
            .with_cookies_from(&started)
            .json(json!({"state": state, "id_token": id_token(&nonce)}))
            .await;

        finished.assert_ok().assert_exact_json(json!({"location": "/caches"}));
        app.get("/caches")
            .with_cookies_from(&finished)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Caches");
    }
}

#[laravel::test]
async fn a_callback_with_another_state_is_refused_and_starts_no_session(app: Application) {
    let http = serve(&[login_config(), Recorded::load("exchange.200")]);
    let (started, _state, nonce) = start(&app).await;

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": "forged-state", "id_token": id_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path(
            "message",
            "The sign-in answer does not match this tab's request (state). It was refused.",
        )
        .assert_session_missing("member");
    http.assert_not_sent(|request| request.url().ends_with("/v1/auth/oidc"));
}

#[laravel::test]
async fn an_id_token_with_another_nonce_is_refused_and_never_sent_to_the_server(app: Application) {
    let http = serve(&[login_config(), Recorded::load("exchange.200")]);
    let (started, state, _nonce) = start(&app).await;

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token("forged-nonce")}))
        .await
        .assert_bad_request()
        .assert_json_path(
            "message",
            "The ID token does not match this tab's request (nonce). It was refused.",
        )
        .assert_session_missing("member");
    http.assert_not_sent(|request| request.url().ends_with("/v1/auth/oidc"));
}

#[laravel::test]
async fn the_callback_works_once(app: Application) {
    let http = serve(&[login_config(), Recorded::load("exchange.200")]);
    let (started, state, nonce) = start(&app).await;
    let callback = json!({"state": state, "id_token": id_token(&nonce)});

    let first = app
        .post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(callback.clone())
        .await;
    first.assert_ok();
    let replayed = app
        .post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(callback.clone())
        .await;
    replayed
        .assert_bad_request()
        .assert_json_path(
            "message",
            "No sign-in is in progress in this tab, or it took too long. Start again.",
        )
        .assert_session_missing("member");
    app.post("/sign-in/callback")
        .with_cookies_from(&first)
        .json(callback)
        .await
        .assert_bad_request();

    let exchanges = |request: &laravel::http::client::Request| request.url().ends_with("/v1/auth/oidc");
    http.assert_sent(exchanges);
    assert_eq!(
        http.sent().iter().filter(|request| exchanges(request)).count(),
        1,
        "one exchange for one sign-in"
    );
}

#[laravel::test]
async fn a_pending_sign_in_older_than_ten_minutes_is_refused(app: Application) {
    let http = serve(&[login_config(), Recorded::load("exchange.200")]);
    let (started, state, nonce) = start(&app).await;
    app.travel(10.minutes());

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path(
            "message",
            "No sign-in is in progress in this tab, or it took too long. Start again.",
        );
    http.assert_not_sent(|request| request.url().ends_with("/v1/auth/oidc"));
}

#[laravel::test]
async fn an_id_token_the_server_refuses_starts_no_session(app: Application) {
    let _http = serve(&[login_config(), Recorded::load("exchange.401")]);
    let (started, state, nonce) = start(&app).await;

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path("message", "The cache server did not accept the sign-in.")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_session_that_has_already_expired_is_refused(app: Application) {
    let expired = Recorded::load("exchange.200").with_body(|body| body["expires_at"] = json!(1_000));
    let _http = serve(&[login_config(), expired]);
    let (started, state, nonce) = start(&app).await;

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path("message", "The cache server issued a session that has already expired.")
        .assert_session_missing("member");
}

#[laravel::test]
async fn the_session_token_never_leaves_the_app(app: Application) {
    let _http = serve(&[login_config(), Recorded::load("exchange.200"), Recorded::load("me.200")]);
    let page = app.get(sign_in_url()).await;
    let (started, state, nonce) = start(&app).await;
    let finished = app
        .post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await;
    let caches = app.get("/caches").with_cookies_from(&finished).await;
    let inertia_visit = app
        .get("/caches")
        .with_cookies_from(&finished)
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await;

    for response in [&page, &started, &finished, &caches, &inertia_visit] {
        response.assert_dont_see(ISSUED_TOKEN);
        for name in ["location", "x-inertia-location", "set-cookie"] {
            let value = response.header(name).unwrap_or_default();
            assert!(!value.contains(ISSUED_TOKEN), "the header {name} carries the token");
        }
    }
    caches.assert_ok().assert_inertia().component("Caches");
}

#[laravel::test]
async fn one_address_starts_at_most_ten_sign_ins_a_minute(app: Application) {
    let _http = serve(&[login_config()]);
    let start = || app.post("/sign-in/start").json(json!({"tenant": context().tenant}));

    for _ in 0..10 {
        start().await.assert_ok();
    }
    start().await.assert_too_many_requests();
    app.travel(1.minutes());
    start().await.assert_ok();
}
