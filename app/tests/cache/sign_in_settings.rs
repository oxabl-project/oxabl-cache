//! The sign-in settings page of a tenant admin: the pair people sign in with, the check that
//! proves a new pair, and the access policies, against answers recorded from a real cache server.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::Value;

use crate::hosted::Logs;
use crate::pages::{id_token, inertia_version, member_session, refusal};
use crate::recorded::{Recorded, context};

const TOKEN: &str = "oxs_member_session_of_the_admin";
const SETTINGS: &str = "/settings/sign-in";
const NEW_CLIENT_ID: &str = "3f6b2a9e-0c4d-4e8f-a1b2-c3d4e5f60718";
const SECOND_ISSUER: &str = "https://login.example.org/tenant-a/v2.0";

const NO_PROOF: &str = "No checked sign-in pair is waiting, or it took longer than ten minutes. Check the pair again.";
const NOT_IN_PROGRESS: &str = "No check of a sign-in pair is in progress in this tab, or it took too long. Start again from the sign-in settings.";
const WRONG_STATE: &str = "The answer does not match this tab's check (state). It was refused.";
const WRONG_NONCE: &str = "The ID token does not match this tab's check (nonce). It was refused.";
const NEEDS_TENANT_ADMIN: &str = "This needs a tenant admin. Your account is not one.";

fn by_admin(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {TOKEN}"))
}

fn me_as_admin() -> Recorded {
    Recorded::load("me.200").with_body(|body| body["tenant_admin"] = json!(true))
}

/// What the page reads besides `/v1/me`.
fn panels() -> Vec<Recorded> {
    vec![
        Recorded::load("sign_in.200"),
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("access_policies.200"),
    ]
}

/// A fake server that gives each recorded answer to its call, by method and address, and refuses
/// any other call.
fn serve(recordings: &[Recorded]) -> HttpFake {
    let mut urls: Vec<String> = Vec::new();
    for recorded in recordings {
        if !urls.contains(&recorded.url()) {
            urls.push(recorded.url());
        }
    }
    urls.into_iter()
        .fold(client::fake(), |fake, url| {
            let answers: Vec<Recorded> = recordings
                .iter()
                .filter(|recorded| recorded.url() == url)
                .cloned()
                .collect();
            fake.with(&url, move |request: &Request| {
                answers
                    .iter()
                    .find(|recorded| recorded.method == request.method().as_str())
                    .map_or_else(|| client::response().status(405), Recorded::response)
            })
        })
        .prevent_stray_requests()
}

fn sent_to(http: &HttpFake, method: &str, path: &str) -> usize {
    http.sent()
        .iter()
        .filter(|request| request.method().as_str() == method && request.url().ends_with(path))
        .count()
}

/// An ID token for the check, with `nonce`, naming a person. The app never checks its signature.
fn proof_token(nonce: &str) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256","typ":"JWT"}"#);
    let claims = json!({
        "iss": context().issuer, "aud": NEW_CLIENT_ID, "sub": "admin-subject",
        "name": "Ada Admin", "email": "ada@example.com", "nonce": nonce, "jti": "only-once",
    });
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("JSON"));

    format!("{header}.{claims}.cHJvb2Ytc2lnbmF0dXJl")
}

/// What a check reads from the server, and `then`.
fn checked(then: Recorded) -> Vec<Recorded> {
    vec![Recorded::load("tenant_oidc_issuers.200"), then]
}

/// The recorded issuers and one more, registered by the tenant but not its sign-in issuer, whose
/// token endpoint and key set are on origins of their own, as Google's are.
fn with_second_issuer() -> Recorded {
    Recorded::load("tenant_oidc_issuers.200").with_body(|body| {
        let mut other = body["issuers"][0].clone();
        other["issuer"] = json!(SECOND_ISSUER);
        other["token_endpoint_origin"] = json!("https://tokens.example.net");
        other["jwks_uri_origin"] = json!("https://keys.example.org");
        body["issuers"].as_array_mut().expect("issuers").push(other);
    })
}

/// Starts a check of the recorded issuer with a new client id, as the admin.
async fn start(app: &Application) -> (TestResponse, String, String) {
    let started = app
        .post("/settings/sign-in/proof")
        .with_session(member_session(TOKEN))
        .json(json!({"issuer": context().issuer, "client_id": NEW_CLIENT_ID}))
        .await;
    started.assert_ok();
    let body = started.json();
    let state = body["state"].as_str().expect("a state").to_owned();
    let nonce = body["nonce"].as_str().expect("a nonce").to_owned();

    (started, state, nonce)
}

/// Starts a check and brings its proof back, so it waits for the admin's word.
async fn proven(app: &Application) -> (TestResponse, String) {
    let (started, state, nonce) = start(app).await;
    let token = proof_token(&nonce);
    let back = app
        .post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;
    back.assert_ok();

    (back, token)
}

/// The settings page shows the notice an action left for it.
fn assert_notice(page: &TestResponse, expected: Value) {
    page.assert_ok()
        .assert_inertia()
        .component("SignInSettings")
        .flash("notice", expected);
}

#[laravel::test]
async fn a_tenant_admin_sees_the_pair_the_issuers_and_the_policies(app: Application) {
    let ctx = context();
    let mut recordings = panels();
    recordings.push(me_as_admin());
    let http = serve(&recordings);

    let page = app.get(SETTINGS).with_session(member_session(TOKEN)).await;

    page.assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;")
        .assert_inertia()
        .component("SignInSettings")
        .equals("tenant", ctx.tenant.as_str())
        .equals("sign_in.status", "ready")
        .equals("sign_in.value.issuer", ctx.issuer.as_str())
        .equals("sign_in.value.client_id", ctx.client_id.as_str())
        .equals("issuers.status", "ready")
        .equals("issuers.value.0.issuer", ctx.issuer.as_str())
        .equals(
            "issuers.value.0.audiences",
            json!([ctx.client_id, format!("oxabl-cache:{}", ctx.tenant)]),
        )
        .equals("issuers.value.0.required_claim", json!(null))
        .equals("issuers.value.1.issuer", "https://idp.test/staff")
        .equals("issuers.value.1.required_claim", json!({"claim": "hd"}))
        .equals("policies.status", "ready")
        .equals("policies.value.0.name", "readers")
        .equals("policies.value.0.claim", "groups")
        .equals("caches.0.id", ctx.cache.as_str())
        .equals("caches.0.display_name", "codebase")
        .equals("proof", json!(null));
    assert_eq!(http.sent().len(), 4, "me, the pair, the issuers and the policies");
    for request in http.sent() {
        assert!(by_admin(&request), "{} carries the admin's token", request.url());
    }
}

#[laravel::test]
async fn the_page_may_reach_every_registered_issuer_with_its_token_endpoint_and_key_set(app: Application) {
    let _http = serve(&[
        me_as_admin(),
        Recorded::load("sign_in.200"),
        with_second_issuer(),
        Recorded::load("access_policies.200"),
    ]);

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_header_contains(
            "content-security-policy",
            "connect-src 'self' https://idp.test https://login.example.org https://tokens.example.net https://keys.example.org;",
        );
}

#[laravel::test]
async fn an_origin_the_server_names_that_is_not_https_is_left_out(app: Application) {
    let issuers = Recorded::load("tenant_oidc_issuers.200").with_body(|body| {
        body["issuers"][0]["token_endpoint_origin"] = json!("http://tokens.idp.test; script-src *");
        body["issuers"][0]["jwks_uri_origin"] = json!(null);
    });
    let _http = serve(&[
        me_as_admin(),
        Recorded::load("sign_in.200"),
        issuers,
        Recorded::load("access_policies.200"),
    ]);

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;");
}

#[laravel::test]
async fn a_tenant_without_a_pair_says_nobody_can_sign_in_yet(app: Application) {
    let _http = serve(&[
        me_as_admin(),
        Recorded::load("sign_in.404"),
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("access_policies.200"),
        Recorded::load("login_config.404"),
    ]);

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;")
        .assert_inertia()
        .equals("sign_in", json!({"status": "ready", "value": null}));
}

#[laravel::test]
async fn a_failed_panel_carries_its_message_and_the_others_render(app: Application) {
    let _http = client::fake()
        .with(
            &format!("{}/v1/tenant/oidc/issuers", crate::recorded::SERVER),
            refusal(503, "unavailable"),
        )
        .with(&me_as_admin().url(), me_as_admin().response())
        .with(
            &Recorded::load("sign_in.200").url(),
            Recorded::load("sign_in.200").response(),
        )
        .with(
            &Recorded::load("access_policies.200").url(),
            Recorded::load("access_policies.200").response(),
        )
        .with(
            &Recorded::load("login_config.200").url(),
            Recorded::load("login_config.200").response(),
        )
        .prevent_stray_requests();

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("issuers.status", "failed")
        .equals("issuers.message", "the cache server answered 503: unavailable")
        .equals("sign_in.status", "ready")
        .equals("policies.status", "ready");
}

#[laravel::test]
async fn a_member_who_is_not_a_tenant_admin_is_told_to_sign_in_as_one_on_a_page_of_its_own(app: Application) {
    let http = serve(&[Recorded::load("me.200")]);

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_session_has("member_sign_in_return_to", SETTINGS)
        .assert_inertia()
        .component("SignInSettingsDenied")
        .equals("tenant", context().tenant.to_string().as_str());
    assert_eq!(http.sent().len(), 1, "only /v1/me");
}

#[laravel::test]
async fn a_guest_goes_to_sign_in(app: Application) {
    let http = serve(&[]);

    app.get(SETTINGS).await.assert_redirect_to("/sign-in");
    app.post("/settings/sign-in/proof")
        .json(json!({"issuer": context().issuer, "client_id": NEW_CLIENT_ID}))
        .await
        .assert_status(401);
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_401_from_the_server_ends_the_session(app: Application) {
    let _http = serve(&[Recorded::load("me.401")]);

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_redirect_contains("reason=expired")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_visit_from_another_page_is_a_full_page_load(app: Application) {
    let http = serve(&[Recorded::load("me.200")]);
    let version = inertia_version(&app).await;

    app.get("/caches")
        .with_session(member_session(TOKEN))
        .header("x-inertia", "true")
        .header("x-inertia-version", version.clone())
        .await
        .assert_ok();
    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .header("x-inertia", "true")
        .header("x-inertia-version", version)
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", SETTINGS);
    assert_eq!(http.sent().len(), 1, "the settings page called nothing");
}

#[laravel::test]
async fn a_change_from_another_site_is_refused(app: Application) {
    let http = serve(&[]);
    let calls = [
        ("PUT", SETTINGS),
        ("DELETE", SETTINGS),
        ("POST", "/settings/sign-in/proof"),
        ("DELETE", "/settings/sign-in/proof"),
        ("POST", "/settings/sign-in/proof/token"),
        ("POST", "/settings/sign-in/access-policies"),
        ("DELETE", "/settings/sign-in/access-policies/readers"),
        ("PUT", "/settings/sign-in/clients/device"),
        ("DELETE", "/settings/sign-in/clients/loopback"),
    ];

    for (method, path) in calls {
        let request = match method {
            "PUT" => app.put(path),
            "DELETE" => app.delete(path),
            _ => app.post(path),
        };
        request
            .header("sec-fetch-site", "cross-site")
            .with_session(member_session(TOKEN))
            .json(json!({"issuer": context().issuer, "client_id": NEW_CLIENT_ID, "state": "s", "id_token": "a.b.c"}))
            .await
            .assert_status(419);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn starting_a_check_keeps_a_pending_proof_and_leaves_the_session_as_it_is(app: Application) {
    let http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);

    let (started, state, nonce) = start(&app).await;

    started
        .assert_json_path("issuer", context().issuer)
        .assert_json_path("client_id", NEW_CLIENT_ID)
        .assert_json_path("scopes", json!(["openid", "profile", "email"]))
        .assert_session_has("pending_sign_in_proof.state", state.as_str())
        .assert_session_has("pending_sign_in_proof.nonce", nonce.as_str())
        .assert_session_has("pending_sign_in_proof.client_id", NEW_CLIENT_ID)
        .assert_session_has("pending_sign_in_proof.connect_src", json!(["https://idp.test"]))
        .assert_session_has("member.token", TOKEN)
        .assert_session_missing("pending_sign_in");
    assert!(state.len() >= 32 && nonce.len() >= 32 && state != nonce);
    http.assert_sent(by_admin);
    app.get("/sign-in/callback")
        .with_cookies_from(&started)
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;");
}

#[laravel::test]
async fn the_callback_page_of_a_check_may_reach_the_token_endpoint_on_a_second_origin(app: Application) {
    let issuers = Recorded::load("tenant_oidc_issuers.200").with_body(|body| {
        body["issuers"][0]["token_endpoint_origin"] = json!("https://idp.test:8443");
    });
    let _http = serve(&[issuers]);
    let (started, _state, _nonce) = start(&app).await;

    app.get("/sign-in/callback")
        .with_cookies_from(&started)
        .await
        .assert_header_contains(
            "content-security-policy",
            "connect-src 'self' https://idp.test https://idp.test:8443;",
        );
}

#[laravel::test]
async fn a_check_on_another_issuer_than_the_sign_in_issuer_may_reach_its_own_endpoints(app: Application) {
    let _http = serve(&[with_second_issuer()]);

    let started = app
        .post("/settings/sign-in/proof")
        .with_session(member_session(TOKEN))
        .json(json!({"issuer": SECOND_ISSUER, "client_id": NEW_CLIENT_ID}))
        .await;

    started.assert_ok().assert_session_has(
        "pending_sign_in_proof.connect_src",
        json!([
            "https://login.example.org",
            "https://tokens.example.net",
            "https://keys.example.org"
        ]),
    );
    app.get("/sign-in/callback")
        .with_cookies_from(&started)
        .await
        .assert_header_contains(
            "content-security-policy",
            "connect-src 'self' https://login.example.org https://tokens.example.net https://keys.example.org;",
        );
}

#[laravel::test]
async fn a_check_names_a_registered_issuer_and_a_printable_client_id(app: Application) {
    let http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);
    let check = |issuer: &str, client_id: &str| {
        app.post("/settings/sign-in/proof")
            .with_session(member_session(TOKEN))
            .json(json!({"issuer": issuer, "client_id": client_id}))
    };

    check("https://idp.test/unregistered", NEW_CLIENT_ID)
        .await
        .assert_unprocessable()
        .assert_json_path("message", "That issuer is not registered for this tenant.")
        .assert_session_missing("pending_sign_in_proof");
    let before = http.sent().len();
    check(&context().issuer, "two words")
        .await
        .assert_unprocessable()
        .assert_json_path(
            "message",
            "A client id is 1 to 256 printable ASCII characters, without spaces.",
        );
    assert_eq!(http.sent().len(), before, "a bad client id never reaches the server");
}

#[laravel::test]
async fn a_check_by_a_member_who_is_not_a_tenant_admin_is_refused(app: Application) {
    let _http = client::fake()
        .with(
            &format!("{}/v1/tenant/oidc/issuers", crate::recorded::SERVER),
            refusal(403, "forbidden"),
        )
        .with(
            &Recorded::load("login_config.200").url(),
            Recorded::load("login_config.200").response(),
        )
        .prevent_stray_requests();

    app.post("/settings/sign-in/proof")
        .with_session(member_session(TOKEN))
        .json(json!({"issuer": context().issuer, "client_id": NEW_CLIENT_ID}))
        .await
        .assert_forbidden()
        .assert_json_path("message", NEEDS_TENANT_ADMIN)
        .assert_session_missing("pending_sign_in_proof");
}

#[laravel::test]
async fn the_proof_comes_back_and_waits_for_the_admins_word(app: Application) {
    let ctx = context();
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("login_config.200")]);
    let http = serve(&recordings);
    let (started, state, nonce) = start(&app).await;
    let token = proof_token(&nonce);
    let cookie = app.config().session.cookie.clone();

    let back = app
        .post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;

    back.assert_ok()
        .assert_exact_json(json!({"location": SETTINGS}))
        .assert_session_missing("pending_sign_in_proof")
        .assert_session_has("sign_in_proof.client_id", NEW_CLIENT_ID)
        .assert_session_has("sign_in_proof.identity.subject", "admin-subject")
        .assert_session_has("member.token", TOKEN);
    assert_eq!(
        started.cookie(&cookie),
        back.cookie(&cookie).or(started.cookie(&cookie)),
        "the check starts no new session"
    );
    let page = app.get(SETTINGS).with_cookies_from(&back).await;
    page.assert_ok()
        .assert_inertia()
        .equals("proof.issuer", ctx.issuer.as_str())
        .equals("proof.client_id", NEW_CLIENT_ID)
        .equals(
            "proof.identity",
            json!({"name": "Ada Admin", "email": "ada@example.com", "subject": "admin-subject"}),
        );
    let inertia_visit = app
        .get("/sign-in/callback")
        .with_cookies_from(&back)
        .header("x-inertia", "true")
        .header("x-inertia-version", inertia_version(&app).await)
        .await;
    for response in [&started, &back, &page, &inertia_visit] {
        response.assert_dont_see(&token);
        response.assert_dont_see("cHJvb2Ytc2lnbmF0dXJl");
    }
    assert_eq!(
        sent_to(&http, "PUT", "/v1/tenant/sign-in"),
        0,
        "nothing is set before the admin's word"
    );
    assert_eq!(
        sent_to(&http, "POST", "/v1/auth/oidc"),
        0,
        "the proof is never exchanged for a session"
    );
}

#[laravel::test]
async fn a_proof_with_another_state_is_refused(app: Application) {
    let _http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);
    let (started, _state, nonce) = start(&app).await;

    app.post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(json!({"state": "forged-state", "id_token": proof_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path("message", WRONG_STATE)
        .assert_session_missing("sign_in_proof");
}

#[laravel::test]
async fn a_proof_with_another_nonce_is_refused(app: Application) {
    let _http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);
    let (started, state, _nonce) = start(&app).await;

    app.post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": proof_token("forged-nonce")}))
        .await
        .assert_bad_request()
        .assert_json_path("message", WRONG_NONCE)
        .assert_session_missing("sign_in_proof");
}

#[laravel::test]
async fn a_proof_comes_back_once(app: Application) {
    let _http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);
    let (started, state, nonce) = start(&app).await;
    let answer = json!({"state": state, "id_token": proof_token(&nonce)});

    let first = app
        .post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(answer.clone())
        .await;
    first.assert_ok();
    app.post("/settings/sign-in/proof/token")
        .with_cookies_from(&first)
        .json(answer)
        .await
        .assert_bad_request()
        .assert_json_path("message", NOT_IN_PROGRESS);
}

#[laravel::test]
async fn a_check_older_than_ten_minutes_is_refused(app: Application) {
    let _http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
    ]);
    let (started, state, nonce) = start(&app).await;
    app.travel(10.minutes());

    app.post("/settings/sign-in/proof/token")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": proof_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path("message", NOT_IN_PROGRESS)
        .assert_session_missing("sign_in_proof");
}

#[laravel::test]
async fn the_proof_never_becomes_a_session(app: Application) {
    let http = serve(&[
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("login_config.200"),
        Recorded::load("exchange.200"),
    ]);
    let (started, state, nonce) = start(&app).await;

    app.post("/sign-in/callback")
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await
        .assert_bad_request()
        .assert_json_path(
            "message",
            "No sign-in is in progress in this tab, or it took too long. Start again.",
        )
        .assert_session_has("member.token", TOKEN);
    assert_eq!(sent_to(&http, "POST", "/v1/auth/oidc"), 0);
}

#[laravel::test]
async fn confirming_sets_the_pair_with_the_proof_once(app: Application) {
    let ctx = context();
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("sign_in_set.204")]);
    let http = serve(&recordings);
    let (back, token) = proven(&app).await;

    let confirmed = app.put(SETTINGS).with_cookies_from(&back).await;

    confirmed
        .assert_redirect_to(SETTINGS)
        .assert_session_missing("sign_in_proof")
        .assert_session_has("member.token", TOKEN);
    http.assert_sent(|request| {
        request.method().as_str() == "PUT"
            && by_admin(request)
            && request.data() == json!({"issuer": ctx.issuer, "client_id": NEW_CLIENT_ID, "id_token": token})
    });
    let page = app.get(SETTINGS).with_cookies_from(&confirmed).await;
    assert_notice(
        &page,
        json!({"kind": "ok", "message": format!("People now sign in with {} and the client id {NEW_CLIENT_ID}.", ctx.issuer)}),
    );
    page.assert_inertia().equals("proof", json!(null));
    page.assert_dont_see(&token);

    let again = app.put(SETTINGS).with_cookies_from(&page).await;
    again.assert_redirect_to(SETTINGS);
    assert_eq!(sent_to(&http, "PUT", "/v1/tenant/sign-in"), 1, "a proof is sent once");
    let page = app.get(SETTINGS).with_cookies_from(&again).await;
    assert_notice(&page, json!({"kind": "error", "message": NO_PROOF}));
}

#[laravel::test]
async fn an_inertia_confirmation_lands_on_a_full_page_load(app: Application) {
    let _http = serve(&checked(Recorded::load("sign_in_set.204")));
    let (back, _token) = proven(&app).await;

    app.put(SETTINGS)
        .with_cookies_from(&back)
        .header("x-inertia", "true")
        .header("x-inertia-version", inertia_version(&app).await)
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", SETTINGS);
}

#[laravel::test]
async fn a_pair_another_tenant_holds_is_refused_with_its_reason(app: Application) {
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("sign_in_set.409")]);
    let _http = serve(&recordings);
    let (back, _token) = proven(&app).await;

    let confirmed = app.put(SETTINGS).with_cookies_from(&back).await;
    let page = app.get(SETTINGS).with_cookies_from(&confirmed).await;

    assert_notice(
        &page,
        json!({"kind": "error", "message": "Another tenant holds this issuer and client id, or released it less than 14 days ago. Register a client of your own at the identity provider and use its client id."}),
    );
}

#[laravel::test]
async fn a_proof_the_server_does_not_accept_is_refused_with_its_reason(app: Application) {
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("sign_in_set.403")]);
    let _http = serve(&recordings);
    let (back, _token) = proven(&app).await;

    let confirmed = app.put(SETTINGS).with_cookies_from(&back).await;
    let page = app.get(SETTINGS).with_cookies_from(&confirmed).await;

    assert_notice(
        &page,
        json!({"kind": "error", "message": "The cache server did not accept the identity provider's token as proof of this pair: the ID token does not prove the issuer and client id."}),
    );
}

#[laravel::test]
async fn a_proof_older_than_ten_minutes_is_never_sent(app: Application) {
    let http = serve(&checked(Recorded::load("sign_in_set.204")));
    let (back, _token) = proven(&app).await;
    app.travel(10.minutes());

    app.put(SETTINGS)
        .with_cookies_from(&back)
        .await
        .assert_redirect_to(SETTINGS)
        .assert_session_missing("sign_in_proof");
    assert_eq!(sent_to(&http, "PUT", "/v1/tenant/sign-in"), 0);
}

#[laravel::test]
async fn cancelling_drops_the_proof_and_changes_nothing(app: Application) {
    let http = serve(&checked(Recorded::load("sign_in_set.204")));
    let (back, _token) = proven(&app).await;

    app.delete("/settings/sign-in/proof")
        .with_cookies_from(&back)
        .await
        .assert_redirect_to(SETTINGS)
        .assert_session_missing("sign_in_proof")
        .assert_session_has("member.token", TOKEN);
    assert_eq!(sent_to(&http, "PUT", "/v1/tenant/sign-in"), 0);
}

#[laravel::test]
async fn clearing_the_pair_says_nobody_can_sign_in(app: Application) {
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("sign_in_clear.204")]);
    let http = serve(&recordings);

    let cleared = app.delete(SETTINGS).with_session(member_session(TOKEN)).await;

    cleared.assert_redirect_to(SETTINGS);
    http.assert_sent(|request| request.method().as_str() == "DELETE" && by_admin(request));
    let page = app.get(SETTINGS).with_cookies_from(&cleared).await;
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The sign-in pair is cleared. Nobody can sign in to the dashboard until a tenant admin sets one."}),
    );
}

fn new_policy() -> Value {
    json!({
        "name": "readers", "issuer": context().issuer, "claim": "groups", "value": "/oxabl-readers",
        "read": [context().cache], "write_personal": [],
    })
}

#[laravel::test]
async fn adding_a_policy_sends_its_grants(app: Application) {
    let ctx = context();
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("access_policy_create.201")]);
    let http = serve(&recordings);

    let added = app
        .post("/settings/sign-in/access-policies")
        .with_session(member_session(TOKEN))
        .json(new_policy())
        .await;

    added.assert_redirect_to(SETTINGS);
    http.assert_sent(|request| {
        request.method().as_str() == "POST"
            && by_admin(request)
            && request.data()
                == json!({
                    "name": "readers", "issuer": ctx.issuer, "claim": "groups", "value": "/oxabl-readers",
                    "grants": [{"cache": ctx.cache.as_str(), "scopes": ["read"]}],
                })
    });
    let page = app.get(SETTINGS).with_cookies_from(&added).await;
    assert_notice(&page, json!({"kind": "ok", "message": "The policy readers is saved."}));
    page.assert_dont_see("/oxabl-readers");
}

#[laravel::test]
async fn a_policy_may_also_grant_personal_writes(app: Application) {
    let ctx = context();
    let http = serve(&[Recorded::load("access_policy_create.201")]);
    let mut policy = new_policy();
    policy["write_personal"] = json!([ctx.cache]);

    app.post("/settings/sign-in/access-policies")
        .with_session(member_session(TOKEN))
        .json(policy)
        .await
        .assert_redirect_to(SETTINGS);
    http.assert_sent(|request| {
        request.data()["grants"] == json!([{"cache": ctx.cache.as_str(), "scopes": ["read", "write:personal"]}])
    });
}

#[laravel::test]
async fn a_policy_with_problems_names_them_all_and_reaches_no_server(app: Application) {
    let mut recordings = panels();
    recordings.push(me_as_admin());
    let http = serve(&recordings);
    let mut policy = new_policy();
    policy["name"] = json!("");
    policy["claim"] = json!("two words");
    policy["read"] = json!([]);
    policy["write_personal"] = json!([context().cache]);

    let added = app
        .post("/settings/sign-in/access-policies")
        .with_session(member_session(TOKEN))
        .json(policy)
        .await;

    added.assert_redirect_to(SETTINGS);
    assert_eq!(sent_to(&http, "POST", "/v1/tenant/access-policies"), 0);
    let page = app.get(SETTINGS).with_cookies_from(&added).await;
    assert_notice(
        &page,
        json!({"kind": "error", "message": "The name is 1 to 128 printable characters. The claim is 1 to 128 printable ASCII characters. Grant read on at least one cache. A grant names a cache that is not one of the tenant's."}),
    );
}

#[laravel::test]
async fn a_policy_named_like_another_is_refused_and_the_same_again_is_kept(app: Application) {
    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("access_policy_create.409")]);
    let _http = serve(&recordings);

    let added = app
        .post("/settings/sign-in/access-policies")
        .with_session(member_session(TOKEN))
        .json(new_policy())
        .await;
    let page = app.get(SETTINGS).with_cookies_from(&added).await;
    assert_notice(
        &page,
        json!({"kind": "error", "message": "Another policy is named readers. Pick another name, or delete that policy first."}),
    );

    let mut recordings = panels();
    recordings.extend([me_as_admin(), Recorded::load("access_policy_create.200")]);
    let _http = serve(&recordings);
    let added = app
        .post("/settings/sign-in/access-policies")
        .with_session(member_session(TOKEN))
        .json(new_policy())
        .await;
    let page = app.get(SETTINGS).with_cookies_from(&added).await;
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The policy readers was already saved as it is."}),
    );
}

#[laravel::test]
async fn deleting_a_policy_names_it_whatever_its_characters(app: Application) {
    let recorded = Recorded::load("access_policy_delete.204");
    let http = serve(std::slice::from_ref(&recorded));

    for (path, name) in [("readers", "readers"), ("team%2Fbuild%20bots", "team/build bots")] {
        app.delete(format!("/settings/sign-in/access-policies/{path}"))
            .with_session(member_session(TOKEN))
            .await
            .assert_redirect_to(SETTINGS);
        http.assert_sent(|request| recorded.matches(request) && request.data() == json!({"name": name}));
    }
}

#[laravel::test]
async fn a_change_by_a_member_who_is_not_a_tenant_admin_says_so(app: Application) {
    let _http = client::fake()
        .with(
            &format!("{}/v1/tenant/access-policies", crate::recorded::SERVER),
            refusal(403, "forbidden"),
        )
        .with(
            &format!("{}/v1/tenant/sign-in", crate::recorded::SERVER),
            refusal(403, "forbidden"),
        )
        .with(&Recorded::load("me.200").url(), me_as_admin().response())
        .with(
            &Recorded::load("sign_in.200").url(),
            Recorded::load("sign_in.200").response(),
        )
        .with(
            &Recorded::load("tenant_oidc_issuers.200").url(),
            Recorded::load("tenant_oidc_issuers.200").response(),
        )
        .with(
            &Recorded::load("login_config.200").url(),
            Recorded::load("login_config.200").response(),
        )
        .prevent_stray_requests();

    let removed = app
        .delete("/settings/sign-in/access-policies/readers")
        .with_session(member_session(TOKEN))
        .await;
    let page = app.get(SETTINGS).with_cookies_from(&removed).await;

    assert_notice(&page, json!({"kind": "error", "message": NEEDS_TENANT_ADMIN}));
}

/// An installed-app secret an admin types in the flow form. Long enough to mean a leak.
const FLOW_SECRET: &str = "fake-settings-client-secret-of-the-tests";
const DEVICE: &str = "/settings/sign-in/clients/device";
const LOOPBACK: &str = "/settings/sign-in/clients/loopback";

/// The self-hosted app with the sessions in the database, so a test reads every session whole.
fn with_stored_sessions() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

/// How many stored sessions hold `text`, and how many there are.
async fn sessions_holding(text: &str) -> (u64, u64) {
    let holding = laravel::db::table("sessions")
        .filter(laravel::db::col("payload").like(format!("%{text}%")))
        .count()
        .await
        .expect("a count");
    let all = laravel::db::table("sessions").count().await.expect("a count");

    (holding, all)
}

/// The page with the flows of the recording whose device and loopback ids wait.
fn panels_with_flows() -> Vec<Recorded> {
    let flows = Recorded::load("sign_in_flows.200");
    vec![
        me_as_admin(),
        Recorded {
            path: "/v1/tenant/sign-in".into(),
            ..flows
        },
        Recorded::load("tenant_oidc_issuers.200"),
        Recorded::load("access_policies.200"),
    ]
}

#[laravel::test]
async fn the_page_shows_each_flow_with_its_state_and_whether_it_has_a_secret(app: Application) {
    app.freeze_second();
    let flows = Recorded::load("sign_in_flows.200").body.expect("a body");
    let _http = serve(&panels_with_flows());

    app.get(SETTINGS)
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals(
            "sign_in.value.clients.device.client_id",
            flows["clients"]["device"]["client_id"].clone(),
        )
        .equals("sign_in.value.clients.device.state", "pending")
        .equals("sign_in.value.clients.device.secret_set", true)
        .equals(
            "sign_in.value.clients.device.pending_until",
            flows["clients"]["device"]["pending_until"].clone(),
        )
        .equals("sign_in.value.clients.loopback.secret_set", false);
}

#[laravel::test(app = with_stored_sessions)]
async fn a_tenant_admin_names_a_flow_client_id_which_waits_and_the_secret_is_kept_nowhere(app: Application) {
    let mut recordings = panels_with_flows();
    recordings.push(Recorded::load("sign_in_client_set.202"));
    let http = serve(&recordings);
    let (logs, guard) = Logs::capture();

    let named = app
        .put(DEVICE)
        .with_session(member_session(TOKEN))
        .json(json!({"client_id": " native-client-id ", "client_secret": FLOW_SECRET}))
        .await;
    let page = app.get(SETTINGS).with_cookies_from(&named).await;
    drop(guard);

    named.assert_redirect_to(SETTINGS);
    http.assert_sent(|request| {
        request.method().as_str() == "PUT"
            && request.url().ends_with("/v1/tenant/sign-in/clients/device")
            && by_admin(request)
            && request.data() == json!({"client_id": "native-client-id", "client_secret": FLOW_SECRET})
    });
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The CLI sign-in (device) client id native-client-id waits for your first oxabl-cache login with it, within 24 hours. Only your own sign-in proves it; until then the server does not accept it."}),
    );
    assert!(FLOW_SECRET.len() >= 20);
    named.assert_dont_see(FLOW_SECRET);
    page.assert_dont_see(FLOW_SECRET);
    let (holding, all) = sessions_holding(FLOW_SECRET).await;
    assert!(all >= 1, "the sessions are stored");
    assert_eq!(holding, 0, "no session holds the secret");
    let (with_token, _) = sessions_holding(TOKEN).await;
    assert!(with_token >= 1, "the stored sessions are readable");
    let logged = logs.text();
    assert!(!logged.contains(FLOW_SECRET), "the log holds the secret: {logged}");
}

#[laravel::test(app = with_stored_sessions)]
async fn a_flow_form_the_server_would_refuse_reaches_no_server_and_flashes_no_secret(app: Application) {
    let http = serve(&panels_with_flows());
    let version = inertia_version(&app).await;
    // As the page sends it: an Inertia visit, which a failed validation answers with a redirect that
    // flashes the input as old input.
    let put = |body: Value| {
        app.put(DEVICE)
            .with_session(member_session(TOKEN))
            .json(body)
            .header("accept", "text/html, application/xhtml+xml")
            .header("x-requested-with", "XMLHttpRequest")
            .header("x-inertia", "true")
            .header("x-inertia-version", version.clone())
    };
    let cases = [
        (
            json!({"client_id": "has a space", "client_secret": FLOW_SECRET}),
            "A client id is 1 to 256 printable ASCII characters, without spaces.",
        ),
        (
            json!({"client_id": "native-client-id", "client_secret": "fake secret with-spaces-of-the-tests"}),
            "A client secret is 1 to 256 printable ASCII characters, without spaces.",
        ),
        (
            json!({"client_id": "native-client-id", "client_secret": FLOW_SECRET, "remove_secret": true}),
            "Type a new secret or remove the secret, not both.",
        ),
    ];

    for (body, message) in cases {
        let refused = put(body).await;
        let page = app.get(SETTINGS).with_cookies_from(&refused).await;
        assert_notice(&page, json!({"kind": "error", "message": message}));
        page.assert_dont_see(FLOW_SECRET);
    }
    put(json!({"client_id": "x".repeat(600), "client_secret": FLOW_SECRET}))
        .await
        .assert_redirect()
        .assert_session_has("_old_input.client_id", "x".repeat(600));

    let (flashed, all) = sessions_holding(&"x".repeat(600)).await;
    assert!(all >= 1 && flashed >= 1, "the stored session holds the old input");
    let (holding, _) = sessions_holding("secret-of-the-tests").await;
    assert_eq!(holding, 0, "no session holds a secret, as old input or otherwise");
    assert_eq!(sent_to(&http, "PUT", "/v1/tenant/sign-in/clients/device"), 0);
}

#[laravel::test]
async fn the_same_id_with_a_new_secret_is_taken_at_once_and_removing_the_secret_sends_null(app: Application) {
    let mut recordings = panels_with_flows();
    recordings.push(Recorded::load("sign_in_client_set.204"));
    let http = serve(&recordings);

    let rotated = app
        .put(DEVICE)
        .with_session(member_session(TOKEN))
        .json(json!({"client_id": "native-client-id", "client_secret": FLOW_SECRET}))
        .await;
    let page = app.get(SETTINGS).with_cookies_from(&rotated).await;
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The CLI sign-in (device) client id is native-client-id."}),
    );
    app.put(DEVICE)
        .with_session(member_session(TOKEN))
        .json(json!({"client_id": "native-client-id", "client_secret": "", "remove_secret": true}))
        .await
        .assert_redirect_to(SETTINGS);
    app.put(DEVICE)
        .with_session(member_session(TOKEN))
        .json(json!({"client_id": "native-client-id"}))
        .await
        .assert_redirect_to(SETTINGS);

    let bodies: Vec<Value> = http
        .sent()
        .iter()
        .filter(|request| request.method().as_str() == "PUT")
        .map(Request::data)
        .collect();
    assert_eq!(
        bodies,
        [
            json!({"client_id": "native-client-id", "client_secret": FLOW_SECRET}),
            json!({"client_id": "native-client-id", "client_secret": null}),
            json!({"client_id": "native-client-id"}),
        ],
        "a new secret, no secret, and the stored secret kept"
    );
}

#[laravel::test]
async fn a_flow_client_id_the_server_refuses_is_said_with_its_reason(app: Application) {
    for (recording, message) in [
        (
            "sign_in_client_set.409",
            "Another tenant holds this client id, or released it less than 14 days ago. Register a client of your own \
             at the identity provider and use its client id.",
        ),
        (
            "sign_in_client_set.400",
            "The cache server refused it: a client id is 1 to 256 printable ASCII characters.",
        ),
    ] {
        let mut recordings = panels_with_flows();
        recordings.push(Recorded::load(recording));
        let _http = serve(&recordings);

        let refused = app
            .put(LOOPBACK)
            .with_session(member_session(TOKEN))
            .json(json!({"client_id": "loopback-client-id"}))
            .await;
        let page = app.get(SETTINGS).with_cookies_from(&refused).await;

        assert_notice(&page, json!({"kind": "error", "message": message}));
    }
}

#[laravel::test]
async fn clearing_a_flow_falls_back_to_the_sign_ins_client_id(app: Application) {
    let mut recordings = panels_with_flows();
    recordings.push(Recorded::load("sign_in_client_clear.204"));
    let http = serve(&recordings);

    let cleared = app.delete(LOOPBACK).with_session(member_session(TOKEN)).await;
    let page = app.get(SETTINGS).with_cookies_from(&cleared).await;

    http.assert_sent(|request| {
        request.method().as_str() == "DELETE"
            && request.url().ends_with("/v1/tenant/sign-in/clients/loopback")
            && by_admin(request)
    });
    assert_notice(
        &page,
        json!({"kind": "ok", "message": "The join (loopback) client id is cleared: that flow uses the sign-in's client id again."}),
    );
}

#[laravel::test]
async fn a_flow_that_is_neither_device_nor_loopback_reaches_no_server(app: Application) {
    let http = serve(&panels_with_flows());

    for request in [
        app.put("/settings/sign-in/clients/browser")
            .json(json!({"client_id": "native-client-id"})),
        app.delete("/settings/sign-in/clients/browser"),
    ] {
        let refused = request.with_session(member_session(TOKEN)).await;
        let page = app.get(SETTINGS).with_cookies_from(&refused).await;
        assert_notice(
            &page,
            json!({"kind": "error", "message": "The flow is device or loopback."}),
        );
    }
    assert_eq!(
        http.sent()
            .iter()
            .filter(|request| request.url().contains("/clients/"))
            .count(),
        0
    );
}
