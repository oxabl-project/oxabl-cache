//! Several client ids per tenant sign-in: the device and loopback flows may each name a
//! client id of their own. One named without a token waits, pending, until the person who
//! named it signs in with it; one named with a fresh token is proven at once. A flow's
//! secret is handed out only by `login-config`, only for its flow, and never logged.

use crate::support::{ADDRESSES, Env, conflict_reason, key, proof, token_of};
use oxabl_cache_e2e::cache_server::{Reply, Tenant};
use oxabl_cache_e2e::idp::clients::{Client, Person};
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::{faketime, netns, workdir::TestDir};
use serde_json::{Value, json};
use std::sync::Arc;

const PEOPLE: &str = "https://idp.test/people";
const BROWSER: &str = "0oa-acme-dashboard";
const DEVICE: &str = "0oa-acme-cli";
const LOOPBACK: &str = "0oa-acme-desktop";
const ADMIN: &str = "admin-person";
const DEVICE_SECRET: &str = "fake-device-client-secret-of-the-tests";
const LOOPBACK_SECRET: &str = "fake-loopback-client-secret-of-the-tests";
const DAY_SECS: i64 = 24 * 60 * 60;

/// A fresh ID token of the people issuer, issued `shift` seconds from now, with a `jti`.
fn token_at(signing: &SigningKey, audience: &str, subject: &str, shift: i64) -> String {
    minted_at(signing, json!(audience), Value::Null, subject, shift)
}

/// [`token_at`] with `aud` and `azp` as given; `Value::Null` leaves `azp` out.
fn minted_at(signing: &SigningKey, aud: Value, azp: Value, subject: &str, shift: i64) -> String {
    let mut claims = tokens::generic(PEOPLE, "", subject);
    claims["aud"] = aud;
    if !azp.is_null() {
        claims["azp"] = azp;
    }
    let issued = tokens::now() + shift;
    claims["iat"] = json!(issued);
    claims["nbf"] = json!(issued);
    claims["exp"] = json!(issued + 600);
    claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
    claims["groups"] = json!(["/staff"]);
    tokens::sign(signing, &claims)
}

fn token(signing: &SigningKey, audience: &str, subject: &str) -> String {
    token_at(signing, audience, subject, 0)
}

/// A tenant whose people sign in at the people issuer with `browser`, and the session of
/// its administrator, a person at that issuer.
struct Org {
    tenant: Tenant,
    session: String,
}

async fn org(env: &Env, tenant: Tenant, signing: &Arc<SigningKey>, browser: &str) -> Org {
    let registered = env
        .server
        .api(
            &tenant.admin,
            "POST",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": PEOPLE, "shape": "custom", "id_claims": ["sub"]})),
        )
        .await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    let set = env
        .set_sign_in(
            &tenant.admin,
            PEOPLE,
            browser,
            &proof(signing, PEOPLE, browser),
        )
        .await;
    assert_eq!(set.status, 204, "{}", set.body);
    let bound = env
        .server
        .operator(
            "POST",
            &format!("/admin/v1/tenants/{}/admins", tenant.id),
            Some(&json!({"issuer": PEOPLE, "subject": ADMIN})),
        )
        .await;
    assert_eq!(bound.status, 201, "{}", bound.body);
    let session = env
        .exchange_for(&tenant.id, &token(signing, browser, ADMIN))
        .await;
    assert_eq!(session.status, 200, "{}", session.body);
    Org {
        tenant,
        session: token_of(&session),
    }
}

/// The env, the people issuer's key and the `acme` tenant as an [`Org`].
async fn world(env: Env) -> (Env, Arc<SigningKey>, Org) {
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let tenant = Tenant {
        id: env.tenant.id.clone(),
        admin: env.tenant.admin.clone(),
        cache: env.tenant.cache.clone(),
    };
    let acme = org(&env, tenant, &signing, BROWSER).await;
    (env, signing, acme)
}

async fn put_client(env: &Env, bearer: &str, flow: &str, body: &Value) -> Reply {
    env.server
        .api(
            bearer,
            "PUT",
            &format!("/v1/tenant/sign-in/clients/{flow}"),
            Some(body),
        )
        .await
}

async fn settings(env: &Env, org: &Org) -> Value {
    let reply = env
        .server
        .api(&org.tenant.admin, "GET", "/v1/tenant/sign-in", None)
        .await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    reply.json()
}

async fn login_config(env: &Env, tenant: &str) -> Reply {
    env.server
        .api(
            "",
            "GET",
            &format!("/v1/auth/login-config?tenant={tenant}"),
            None,
        )
        .await
}

async fn audiences(env: &Env, org: &Org) -> Value {
    let listed = env
        .server
        .api(&org.tenant.admin, "GET", "/v1/tenant/oidc/issuers", None)
        .await;
    assert_eq!(listed.status, 200, "{}", listed.body);
    listed.json()["issuers"]
        .as_array()
        .expect("issuers")
        .iter()
        .find(|entry| entry["issuer"] == PEOPLE)
        .map_or(Value::Null, |entry| entry["audiences"].clone())
}

fn accepts(audiences: &Value, id: &str) -> bool {
    audiences
        .as_array()
        .is_some_and(|list| list.contains(&json!(id)))
}

/// Proves `id` for `flow` at once with a fresh token of the administrator.
async fn prove(env: &Env, org: &Org, signing: &SigningKey, flow: &str, id: &str) -> Reply {
    put_client(
        env,
        &org.session,
        flow,
        &json!({"client_id": id, "id_token": token(signing, id, ADMIN)}),
    )
    .await
}

/// Posts a form to the fake identity provider; its status and JSON answer.
async fn post_form(http: &reqwest::Client, url: &str, form: &[(&str, &str)]) -> (u16, Value) {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let answer = http
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .expect("a request to the provider");
    let status = answer.status().as_u16();
    let bytes = answer.bytes().await.expect("the provider's answer");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn pkce() -> (String, String) {
    use base64::Engine;
    let verifier = oxabl_cache_e2e::random::hex(32);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, verifier.as_bytes()),
    );
    (verifier, challenge)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pending_device_id_becomes_active_on_the_naming_admins_first_device_sign_in() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let named = put_client(
        &env,
        &acme.session,
        "device",
        &json!({"client_id": DEVICE, "client_secret": DEVICE_SECRET}),
    )
    .await;
    assert_eq!(named.status, 202, "{}", named.body);
    assert_eq!(named.json()["state"], "pending");
    let until = named.json()["pending_until"]
        .as_i64()
        .expect("pending_until");
    let expected = tokens::now() + DAY_SECS;
    assert!(
        (expected - 60..=expected + 60).contains(&until),
        "a pending id waits 24 hours: {until}"
    );
    let shown = settings(&env, &acme).await;
    assert_eq!(
        shown["clients"]["device"],
        json!({"client_id": DEVICE, "state": "pending", "pending_until": until, "secret_set": true})
    );
    assert!(!accepts(&audiences(&env, &acme).await, DEVICE));

    env.idp.clients(
        "/people",
        Person {
            key: signing.clone(),
            subject: ADMIN.to_owned(),
            claims: json!({}),
            pairwise: false,
            project: None,
        },
        vec![
            Client {
                id: BROWSER.to_owned(),
                code: true,
                device: false,
                secret: None,
                redirects: Vec::new(),
            },
            Client {
                id: DEVICE.to_owned(),
                code: false,
                device: true,
                secret: Some(DEVICE_SECRET.to_owned()),
                redirects: Vec::new(),
            },
        ],
    );
    let config = login_config(&env, &acme.tenant.id).await.json();
    assert_eq!(
        config["clients"]["device"]["client_secret"], DEVICE_SECRET,
        "login-config hands out the device secret"
    );
    let http = env.idp_http();
    let (verifier, challenge) = pkce();
    let device_form = |client: &'static str| {
        [
            ("client_id", client),
            ("scope", "openid"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ]
    };
    let device = "https://idp.test/people/device";
    let (refused, _) = post_form(&http, device, &device_form(BROWSER)).await;
    assert_eq!(refused, 400, "the browser client has no device grant");
    let (status, started) = post_form(&http, device, &device_form(DEVICE)).await;
    assert_eq!(status, 200, "{started}");
    let device_code = started["device_code"].as_str().expect("device code");
    let poll = |secret: Option<&'static str>| {
        let mut form = vec![
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", DEVICE),
            ("device_code", device_code),
            ("code_verifier", verifier.as_str()),
        ];
        if let Some(secret) = secret {
            form.push(("client_secret", secret));
        }
        form
    };
    let token_url = "https://idp.test/people/token";
    let (unpaid, _) = post_form(&http, token_url, &poll(None)).await;
    assert_eq!(unpaid, 401, "the device client needs its secret");
    let (wrong, _) = post_form(
        &http,
        token_url,
        &poll(Some("fake-wrong-secret-of-the-tests")),
    )
    .await;
    assert_eq!(wrong, 401, "and the right one");
    let (status, granted) = post_form(&http, token_url, &poll(Some(DEVICE_SECRET))).await;
    assert_eq!(status, 200, "{granted}");
    let id_token = granted["id_token"].as_str().expect("id token");
    let requests = env.idp.client_requests("/people");
    assert!(
        requests
            .iter()
            .all(|request| !request.secret || request.endpoint == "token"),
        "the secret goes only to the token endpoint: {requests:?}"
    );

    let session = env.exchange_for(&acme.tenant.id, id_token).await;
    assert_eq!(
        session.status, 200,
        "the first device sign-in completes the id and signs in: {}",
        session.body
    );
    let admin = env
        .server
        .api(&token_of(&session), "GET", "/v1/tenant/sign-in", None)
        .await;
    assert_eq!(admin.status, 200, "it is the administrator's session");
    assert_eq!(admin.json()["clients"]["device"]["state"], "active");
    assert_eq!(
        admin.json()["clients"]["device"]["pending_until"],
        Value::Null
    );
    assert!(accepts(&audiences(&env, &acme).await, DEVICE));
    let again = env
        .exchange_for(&acme.tenant.id, &token(&signing, DEVICE, ADMIN))
        .await;
    assert_eq!(
        again.status, 200,
        "an active id is an accepted audience: {}",
        again.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_a_fresh_unused_token_of_the_naming_person_completes_a_pending_id() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let naming = json!({"client_id": DEVICE});
    let name = || put_client(&env, &acme.session, "device", &naming);
    assert_eq!(name().await.status, 202);
    let still_pending = || async {
        let shown = settings(&env, &acme).await;
        shown["clients"]["device"]["state"] == "pending"
    };

    let other = env
        .exchange_for(&acme.tenant.id, &token(&signing, DEVICE, "someone-else"))
        .await;
    assert_eq!(other.status, 401, "another subject: {}", other.body);
    assert!(
        still_pending().await,
        "another subject does not complete it"
    );
    assert!(
        env.server
            .log()
            .contains("the ID token names another person than the one who named the client id"),
        "the operator learns why"
    );
    let old = env
        .exchange_for(
            &acme.tenant.id,
            &token_at(&signing, DEVICE, ADMIN, -11 * 60),
        )
        .await;
    assert_eq!(
        old.status, 401,
        "a token older than 10 minutes: {}",
        old.body
    );
    assert!(still_pending().await, "an old token does not complete it");

    let good = token(&signing, DEVICE, ADMIN);
    assert_eq!(env.exchange_for(&acme.tenant.id, &good).await.status, 200);
    let cleared = env
        .server
        .api(
            &acme.session,
            "DELETE",
            "/v1/tenant/sign-in/clients/device",
            None,
        )
        .await;
    assert_eq!(cleared.status, 204, "{}", cleared.body);
    assert_eq!(name().await.status, 202, "named again, pending again");
    let replayed = env.exchange_for(&acme.tenant.id, &good).await;
    assert_eq!(replayed.status, 401, "a used token: {}", replayed.body);
    assert!(still_pending().await, "a used token does not complete it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pending_id_opens_no_session_before_its_completion() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let policy = env
        .server
        .api(
            &acme.tenant.admin,
            "POST",
            "/v1/tenant/access-policies",
            Some(&json!({
                "name": "staff", "issuer": PEOPLE, "claim": "groups", "value": "/staff",
                "grants": [{"cache": acme.tenant.cache, "scopes": ["read"]}],
            })),
        )
        .await;
    assert_eq!(policy.status, 201, "{}", policy.body);
    let staff = env
        .exchange_for(&acme.tenant.id, &token(&signing, BROWSER, "ana"))
        .await;
    assert_eq!(staff.status, 200, "a member signs in with the browser id");
    assert_eq!(
        put_client(&env, &acme.session, "device", &json!({"client_id": DEVICE}))
            .await
            .status,
        202
    );
    let early = env
        .exchange_for(&acme.tenant.id, &token(&signing, DEVICE, "ana"))
        .await;
    assert_eq!(
        early.status, 401,
        "a member's token for a pending id opens no session: {}",
        early.body
    );
    assert!(
        !accepts(&audiences(&env, &acme).await, DEVICE),
        "a pending id is no accepted audience"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_admin_token_names_a_flow_id_only_with_a_proof() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let bare = put_client(
        &env,
        &acme.tenant.admin,
        "loopback",
        &json!({"client_id": LOOPBACK}),
    )
    .await;
    assert_eq!(
        bare.status, 403,
        "a token without a subject cannot bind a pending id: {}",
        bare.body
    );
    let proven = put_client(
        &env,
        &acme.tenant.admin,
        "loopback",
        &json!({"client_id": LOOPBACK, "id_token": token(&signing, LOOPBACK, ADMIN)}),
    )
    .await;
    assert_eq!(proven.status, 204, "{}", proven.body);
    assert_eq!(
        settings(&env, &acme).await["clients"]["loopback"]["state"],
        "active"
    );
    let unproven = put_client(
        &env,
        &acme.tenant.admin,
        "device",
        &json!({"client_id": DEVICE, "id_token": token(&signing, "another-app", ADMIN)}),
    )
    .await;
    assert_eq!(
        unproven.status, 403,
        "a token for another id: {}",
        unproven.body
    );
    let flows = [("sideways", 400), ("device", 400)];
    for (flow, status) in flows {
        let body = if flow == "device" {
            json!({"client_id": BROWSER, "client_secret": DEVICE_SECRET})
        } else {
            json!({"client_id": DEVICE})
        };
        let refused = put_client(&env, &acme.session, flow, &body).await;
        assert_eq!(refused.status, status, "{flow}: {}", refused.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_tenant_gets_a_conflict_for_an_active_id_and_held_on_completion() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let globex = env.server.tenant("globex").await;
    let globex = org(&env, globex, &signing, "0oa-globex-dashboard").await;
    assert_eq!(
        prove(&env, &acme, &signing, "device", DEVICE).await.status,
        204
    );

    let named = put_client(
        &env,
        &globex.session,
        "device",
        &json!({"client_id": DEVICE}),
    )
    .await;
    assert_eq!(named.status, 409, "{}", named.body);
    assert_eq!(conflict_reason(&named), "audience_held");
    let proven = prove(&env, &globex, &signing, "device", DEVICE).await;
    assert_eq!(proven.status, 409, "{}", proven.body);

    let pending = put_client(
        &env,
        &globex.session,
        "loopback",
        &json!({"client_id": LOOPBACK}),
    )
    .await;
    assert_eq!(pending.status, 202, "a free id is named: {}", pending.body);
    assert_eq!(
        prove(&env, &acme, &signing, "loopback", LOOPBACK)
            .await
            .status,
        204,
        "a pending id reserves nothing: the first tenant to prove it holds it"
    );
    let completed = env
        .exchange_for(&globex.tenant.id, &token(&signing, LOOPBACK, ADMIN))
        .await;
    assert_eq!(completed.status, 401, "{}", completed.body);
    assert_eq!(
        settings(&env, &globex).await["clients"]["loopback"]["state"],
        "held"
    );
    let config = login_config(&env, &globex.tenant.id).await.json();
    assert_eq!(config["clients"]["loopback"]["state"], "held");
    assert!(
        env.server
            .log()
            .contains("another tenant holds the client id")
    );
    assert!(!accepts(&audiences(&env, &globex).await, LOOPBACK));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleared_flow_id_stays_reserved_for_fourteen_days() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let clock = TestDir::new("clock").expect("clock dir");
    let offset = clock.path().join("offset");
    faketime::set_offset(&offset, "+0");
    let env = Env::with_environment("", &faketime::adjustable(&offset)).await;
    let (env, signing, acme) = world(env).await;
    let globex = env.server.tenant("globex").await;
    let globex = org(&env, globex, &signing, "0oa-globex-dashboard").await;
    assert_eq!(
        prove(&env, &acme, &signing, "device", DEVICE).await.status,
        204
    );
    let cleared = env
        .server
        .api(
            &acme.session,
            "DELETE",
            "/v1/tenant/sign-in/clients/device",
            None,
        )
        .await;
    assert_eq!(cleared.status, 204, "{}", cleared.body);
    assert!(
        !accepts(&audiences(&env, &acme).await, DEVICE),
        "a cleared id is no audience"
    );
    let config = login_config(&env, &acme.tenant.id).await.json();
    assert_eq!(config["clients"]["device"]["client_id"], BROWSER);
    let reserved = prove(&env, &globex, &signing, "device", DEVICE).await;
    assert_eq!(reserved.status, 409, "{}", reserved.body);

    let late = token_at(&signing, DEVICE, ADMIN, 14 * DAY_SECS + 60);
    faketime::set_offset(&offset, &format!("+{}", 14 * DAY_SECS + 60));
    let free = put_client(
        &env,
        &globex.tenant.admin,
        "device",
        &json!({"client_id": DEVICE, "id_token": late}),
    )
    .await;
    assert_eq!(
        free.status, 204,
        "after fourteen days another tenant takes it: {}",
        free.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pending_id_expires_after_a_day() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let clock = TestDir::new("clock").expect("clock dir");
    let offset = clock.path().join("offset");
    faketime::set_offset(&offset, "+0");
    let env = Env::with_environment("", &faketime::adjustable(&offset)).await;
    let (env, signing, acme) = world(env).await;
    assert_eq!(
        put_client(&env, &acme.session, "device", &json!({"client_id": DEVICE}))
            .await
            .status,
        202
    );
    let late = token_at(&signing, DEVICE, ADMIN, DAY_SECS + 60);
    faketime::set_offset(&offset, &format!("+{}", DAY_SECS + 60));
    let refused = env.exchange_for(&acme.tenant.id, &late).await;
    assert_eq!(
        refused.status, 401,
        "an expired pending id: {}",
        refused.body
    );
    let shown = settings(&env, &acme).await;
    assert_eq!(
        shown["clients"]["device"],
        json!({"client_id": BROWSER, "state": "active", "pending_until": null, "secret_set": false}),
        "the device flow falls back to the sign-in's client id"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_issuer_releases_both_flow_ids() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let globex = env.server.tenant("globex").await;
    let globex = org(&env, globex, &signing, "0oa-globex-dashboard").await;
    assert_eq!(
        prove(&env, &acme, &signing, "device", DEVICE).await.status,
        204
    );
    assert_eq!(
        prove(&env, &acme, &signing, "loopback", LOOPBACK)
            .await
            .status,
        204
    );
    let elsewhere = key(Alg::Es256, "other-1");
    env.idp.publish("/other", vec![elsewhere.clone()]);
    let other = "https://idp.test/other";
    assert_eq!(env.register(other, "custom", &["sub"]).await.status, 201);
    let moved = env
        .set_sign_in(
            &acme.tenant.admin,
            other,
            "other-app",
            &proof(&elsewhere, other, "other-app"),
        )
        .await;
    assert_eq!(moved.status, 204, "{}", moved.body);
    let shown = settings(&env, &acme).await;
    for flow in ["device", "loopback"] {
        assert_eq!(
            shown["clients"][flow]["client_id"], "other-app",
            "{flow} follows the new sign-in"
        );
    }
    let left = audiences(&env, &acme).await;
    assert!(
        !accepts(&left, DEVICE) && !accepts(&left, LOOPBACK),
        "{left}"
    );
    for (flow, id) in [("device", DEVICE), ("loopback", LOOPBACK)] {
        let reserved = prove(&env, &globex, &signing, flow, id).await;
        assert_eq!(reserved.status, 409, "{id} is reserved: {}", reserved.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_release_route_frees_a_flow_id() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let globex = env.server.tenant("globex").await;
    let globex = org(&env, globex, &signing, "0oa-globex-dashboard").await;
    assert_eq!(
        prove(&env, &acme, &signing, "device", DEVICE).await.status,
        204
    );
    let path = format!("/admin/v1/tenants/{}", acme.tenant.id);
    let suspended = env
        .server
        .operator("PATCH", &path, Some(&json!({"status": "suspended"})))
        .await;
    assert_eq!(suspended.status, 200, "{}", suspended.body);
    let released = env
        .server
        .operator(
            "POST",
            "/admin/v1/audiences/release",
            Some(&json!({
                "tenant": acme.tenant.id, "issuer": PEOPLE, "audience": DEVICE,
                "skip_reservation": true,
            })),
        )
        .await;
    assert_eq!(released.status, 204, "{}", released.body);
    let taken = prove(&env, &globex, &signing, "device", DEVICE).await;
    assert_eq!(taken.status, 204, "the id is free: {}", taken.body);
    let resumed = env
        .server
        .operator("PATCH", &path, Some(&json!({"status": "active"})))
        .await;
    assert_eq!(resumed.status, 200, "{}", resumed.body);
    let shown = settings(&env, &acme).await;
    assert_eq!(shown["client_id"], BROWSER, "the sign-in stays");
    assert_eq!(
        shown["clients"]["device"]["client_id"], BROWSER,
        "the device flow falls back to the sign-in's client id"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_join_token_must_be_for_the_loopback_client() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let policy = env
        .server
        .api(
            &acme.tenant.admin,
            "POST",
            "/v1/tenant/access-policies",
            Some(&json!({
                "name": "staff", "issuer": PEOPLE, "claim": "groups", "value": "/staff",
                "grants": [{"cache": acme.tenant.cache, "scopes": ["read"]}],
            })),
        )
        .await;
    assert_eq!(policy.status, 201, "{}", policy.body);
    assert_eq!(
        prove(&env, &acme, &signing, "device", DEVICE).await.status,
        204
    );
    assert_eq!(
        prove(&env, &acme, &signing, "loopback", LOOPBACK)
            .await
            .status,
        204
    );
    let session = env
        .exchange_for(&acme.tenant.id, &token(&signing, DEVICE, "ana"))
        .await;
    assert_eq!(session.status, 200, "{}", session.body);
    let session = token_of(&session);
    let descriptor = crate::join::DEVICE;
    let nonce = crate::join::nonce(&acme.tenant.cache, descriptor);
    let join_token = |audience: &str| {
        let mut claims = tokens::generic(PEOPLE, audience, "ana");
        claims["groups"] = json!(["/staff"]);
        claims["nonce"] = json!(nonce);
        tokens::sign(&signing, &claims)
    };
    let file = |id_token: String| {
        let session = session.clone();
        let env = &env;
        let cache = acme.tenant.cache.clone();
        async move {
            env.server
                .api(
                    &session,
                    "POST",
                    &format!("/v1/caches/{cache}/join-requests"),
                    Some(&json!({"descriptor": descriptor, "id_token": id_token})),
                )
                .await
        }
    };
    for audience in [DEVICE, BROWSER] {
        let refused = file(join_token(audience)).await;
        assert_eq!(refused.status, 400, "{audience}: {}", refused.body);
        assert!(
            refused.body.contains("loopback client"),
            "{audience}: {}",
            refused.body
        );
    }
    let filed = file(join_token(LOOPBACK)).await;
    assert_eq!(filed.status, 201, "{}", filed.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn login_config_shows_each_secret_only_for_its_flow_and_no_log_line_holds_one() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
        assert!(secret.len() >= 20, "a leak check searches a long value");
    }
    assert_eq!(
        put_client(
            &env,
            &acme.session,
            "device",
            &json!({"client_id": DEVICE, "client_secret": DEVICE_SECRET}),
        )
        .await
        .status,
        202
    );
    let config = login_config(&env, &acme.tenant.id).await.json();
    assert_eq!(config["clients"]["device"]["client_secret"], DEVICE_SECRET);
    assert!(
        config["clients"]["loopback"].get("client_secret").is_none(),
        "{config}"
    );
    assert_eq!(config["clients"]["browser"], json!({"client_id": BROWSER}));
    assert_eq!(
        config["client_id"], BROWSER,
        "the old member keeps its meaning"
    );

    let loopback = put_client(
        &env,
        &acme.session,
        "loopback",
        &json!({
            "client_id": LOOPBACK, "client_secret": LOOPBACK_SECRET,
            "id_token": token(&signing, LOOPBACK, ADMIN),
        }),
    )
    .await;
    assert_eq!(loopback.status, 204, "{}", loopback.body);
    let config = login_config(&env, &acme.tenant.id).await;
    assert_eq!(
        config.json()["clients"]["device"]["client_secret"],
        DEVICE_SECRET
    );
    assert_eq!(
        config.json()["clients"]["loopback"]["client_secret"],
        LOOPBACK_SECRET
    );
    let kept = put_client(
        &env,
        &acme.session,
        "loopback",
        &json!({"client_id": LOOPBACK}),
    )
    .await;
    assert_eq!(
        kept.status, 204,
        "a secret-only change needs no proof: {}",
        kept.body
    );
    let shown = settings(&env, &acme).await;
    assert_eq!(
        shown["clients"]["loopback"]["secret_set"], true,
        "absent keeps it"
    );
    assert_eq!(shown["clients"]["loopback"]["state"], "active");
    let removed = put_client(
        &env,
        &acme.session,
        "loopback",
        &json!({"client_id": LOOPBACK, "client_secret": null}),
    )
    .await;
    assert_eq!(removed.status, 204, "{}", removed.body);
    let config = login_config(&env, &acme.tenant.id).await.json();
    assert!(config["clients"]["loopback"].get("client_secret").is_none());

    let rotated = put_client(
        &env,
        &acme.session,
        "loopback",
        &json!({"client_id": LOOPBACK, "client_secret": LOOPBACK_SECRET}),
    )
    .await;
    assert_eq!(rotated.status, 204, "{}", rotated.body);
    let settings_body = env
        .server
        .api(&acme.tenant.admin, "GET", "/v1/tenant/sign-in", None)
        .await
        .body;
    let created = env
        .server
        .operator(
            "POST",
            &format!("/admin/v1/tenants/{}/admins", acme.tenant.id),
            Some(&json!({
                "issuer": PEOPLE, "client_id": BROWSER,
                "id_token": token(&signing, BROWSER, "second-admin"),
                "clients": {"device": {"client_id": DEVICE, "client_secret": DEVICE_SECRET}},
            })),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body);

    let log = env.server.log();
    assert!(
        log.contains("\"sign_in_client_changed\"") && log.contains("\"admin_bound\""),
        "the changes were logged at all:\n{log}"
    );
    assert!(log.contains(&format!("\"device_client_id\":\"{DEVICE}\"")));
    for secret in [DEVICE_SECRET, LOOPBACK_SECRET] {
        assert!(!log.contains(secret), "a client secret is in the log");
        assert!(
            !settings_body.contains(secret),
            "the settings never show a secret: {settings_body}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tenant_born_with_flow_ids_has_them_pending_for_its_first_admin() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let admin = |clients: Value| {
        json!({
            "name": "initech",
            "admin": {
                "issuer": PEOPLE, "client_id": BROWSER,
                "id_token": token(&signing, BROWSER, ADMIN),
                "clients": clients,
            },
        })
    };
    let refused = env
        .server
        .operator(
            "POST",
            "/admin/v1/tenants",
            Some(&admin(
                json!({"device": {"client_id": BROWSER, "client_secret": DEVICE_SECRET}}),
            )),
        )
        .await;
    assert_eq!(
        refused.status, 400,
        "the browser id has no secret: {}",
        refused.body
    );
    let created = env
        .server
        .operator(
            "POST",
            "/admin/v1/tenants",
            Some(&admin(json!({
                "device": {"client_id": DEVICE, "client_secret": DEVICE_SECRET},
                "loopback": {"client_id": LOOPBACK},
            }))),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body);
    let tenant = created.json()["id"].as_str().expect("id").to_owned();
    let config = login_config(&env, &tenant).await.json();
    assert_eq!(
        config["clients"]["device"],
        json!({"client_id": DEVICE, "state": "pending", "client_secret": DEVICE_SECRET})
    );
    assert_eq!(
        config["clients"]["loopback"],
        json!({"client_id": LOOPBACK, "state": "pending"})
    );
    let stranger = env
        .exchange_for(&tenant, &token(&signing, DEVICE, "someone-else"))
        .await;
    assert_eq!(stranger.status, 401);
    let first = env
        .exchange_for(&tenant, &token(&signing, LOOPBACK, ADMIN))
        .await;
    assert_eq!(
        first.status, 200,
        "the first admin's join completes the loopback id: {}",
        first.body
    );
    let config = login_config(&env, &tenant).await.json();
    assert_eq!(config["clients"]["loopback"]["state"], "active");
    assert_eq!(config["clients"]["device"]["state"], "pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_audience_array_completes_a_pending_id_only_when_azp_names_it() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let (env, signing, acme) = world(Env::start().await).await;
    let named = put_client(&env, &acme.session, "device", &json!({"client_id": DEVICE})).await;
    assert_eq!(named.status, 202, "{}", named.body);
    let state = || async { settings(&env, &acme).await["clients"]["device"]["state"].clone() };
    let project = json!([BROWSER, DEVICE, LOOPBACK, "project-acme"]);
    let minted = |aud: &Value, azp: Value| minted_at(&signing, aud.clone(), azp, ADMIN, 0);

    let refusals = [
        ("an aud array without azp", minted(&project, Value::Null)),
        (
            "an aud array whose azp is another application of the project",
            minted(&project, json!(LOOPBACK)),
        ),
        (
            "the device id alone, azp naming another client",
            minted(&json!(DEVICE), json!(LOOPBACK)),
        ),
        (
            "an aud array with a member that is not a string",
            minted(&json!([DEVICE, 7]), json!(DEVICE)),
        ),
    ];
    for (what, token) in &refusals {
        let refused = env.exchange_for(&acme.tenant.id, token).await;
        assert_eq!(refused.status, 401, "{what}: {}", refused.body);
        assert_eq!(state().await, "pending", "{what} completes nothing");
    }
    let browser = env
        .exchange_for(&acme.tenant.id, &minted(&project, json!(BROWSER)))
        .await;
    assert_eq!(
        browser.status, 200,
        "azp naming the browser client signs in with it: {}",
        browser.body
    );
    assert_eq!(
        state().await,
        "pending",
        "a token issued to the browser client does not complete the device's id"
    );

    let completed = env
        .exchange_for(&acme.tenant.id, &minted(&project, json!(DEVICE)))
        .await;
    assert_eq!(
        completed.status, 200,
        "azp naming the device client completes it: {}",
        completed.body
    );
    assert_eq!(state().await, "active");
    assert!(accepts(&audiences(&env, &acme).await, DEVICE));
}
