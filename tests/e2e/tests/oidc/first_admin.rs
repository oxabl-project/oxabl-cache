//! A tenant born with its first administrator: a scoped operator token creates it with an
//! ID token that proves the sign-in pair, in one transaction. The admins route binds an
//! administrator by ID token too, and only for an unscoped token.

use crate::support::{ADDRESSES, Env, conflict_reason, error_code, key, proof};
use oxabl_cache_e2e::cache_server::Reply;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

const PEOPLE: &str = "https://idp.test/people";
const CLIENT_ID: &str = "0oa-new-dashboard";
const SUBJECT: &str = "admin-person";

/// A scoped operator token, as the hosted app holds.
async fn app_token(env: &Env) -> String {
    let created = env
        .server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({
                "name": "app",
                "scopes": ["tenants:read", "tenants:write", "tenants:delete", "usage", "health"],
            })),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body);
    created.json()["token"].as_str().expect("token").to_owned()
}

fn body(name: &str, client_id: &str, id_token: &str) -> Value {
    json!({
        "name": name,
        "rate": 40,
        "burst": 80,
        "admin": {"issuer": PEOPLE, "client_id": client_id, "id_token": id_token},
    })
}

async fn create(env: &Env, token: &str, body: &Value) -> Reply {
    env.server
        .operator_as(token, "POST", "/admin/v1/tenants", Some(body))
        .await
}

async fn tenant_names(env: &Env) -> Vec<String> {
    let listed = env.server.operator("GET", "/admin/v1/tenants", None).await;
    assert_eq!(listed.status, 200, "{}", listed.body);
    listed.json()["tenants"]
        .as_array()
        .expect("tenants")
        .iter()
        .map(|tenant| tenant["name"].as_str().expect("name").to_owned())
        .collect()
}

fn signed_at(signing: &SigningKey, audience: &str, issued: i64, jti: &str) -> String {
    let mut claims = tokens::generic(PEOPLE, audience, SUBJECT);
    claims["iat"] = json!(issued);
    claims["jti"] = json!(jti);
    tokens::sign(signing, &claims)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scoped_token_creates_a_tenant_with_its_first_admin_and_a_retry_is_a_200() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let app = app_token(&env).await;
    let good = proof(&signing, PEOPLE, CLIENT_ID);

    let created = create(&env, &app, &body("globex", CLIENT_ID, &good)).await;
    assert_eq!(created.status, 201, "{}", created.body);
    let tenant = created.json()["id"].as_str().expect("id").to_owned();
    assert_eq!(created.json()["name"], "globex");
    assert_eq!(created.json()["rate"], 40);
    assert_eq!(created.json()["suspended_at"], Value::Null);

    let retried = create(&env, &app, &body("globex", CLIENT_ID, &good)).await;
    assert_eq!(
        retried.status, 200,
        "the same request again: {}",
        retried.body
    );
    assert_eq!(retried.json()["id"], tenant.as_str(), "the same tenant");
    let elsewhere = create(&env, &app, &body("initech", CLIENT_ID, &good)).await;
    assert_eq!(
        elsewhere.status, 403,
        "the same token for another name: {}",
        elsewhere.body
    );
    let changed = create(
        &env,
        &app,
        &json!({"name": "globex", "rate": 41, "burst": 80,
                "admin": {"issuer": PEOPLE, "client_id": CLIENT_ID, "id_token": good}}),
    )
    .await;
    assert_eq!(
        changed.status, 409,
        "the same token with other limits: {}",
        changed.body
    );
    assert!(!tenant_names(&env).await.contains(&"initech".to_owned()));

    let route = format!("/v1/auth/login-config?tenant={tenant}");
    let config = env.server.api("", "GET", &route, None).await;
    assert_eq!(
        config.status, 200,
        "the tenant is born with its sign-in: {}",
        config.body
    );
    assert_eq!(config.json()["issuer"], PEOPLE);
    assert_eq!(config.json()["client_id"], CLIENT_ID);
    let person = tokens::sign(&signing, &tokens::generic(PEOPLE, CLIENT_ID, SUBJECT));
    let session = env.exchange_for(&tenant, &person).await;
    assert_eq!(
        session.status, 200,
        "the first admin signs in: {}",
        session.body
    );
    let token = session.json()["token"].as_str().expect("token").to_owned();
    let issuers = env
        .server
        .api(&token, "GET", "/v1/tenant/oidc/issuers", None)
        .await;
    assert_eq!(
        issuers.status, 200,
        "the first admin holds tenant:admin: {}",
        issuers.body
    );
    let stranger = tokens::sign(
        &signing,
        &tokens::generic(PEOPLE, CLIENT_ID, "someone-else"),
    );
    assert_eq!(env.exchange_for(&tenant, &stranger).await.status, 401);

    let read = env
        .server
        .operator_as(&app, "GET", &format!("/admin/v1/tenants/{tenant}"), None)
        .await;
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.json()["name"], "globex");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proof_that_fails_creates_nothing() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let app = app_token(&env).await;
    let now = tokens::now();
    let refusals = [
        ("another audience", proof(&signing, PEOPLE, "0oa-other-app")),
        (
            "a key the issuer never published",
            proof(&key(Alg::Es256, "people-1"), PEOPLE, CLIENT_ID),
        ),
        (
            "an old token",
            signed_at(&signing, CLIENT_ID, now - 11 * 60, "old-one"),
        ),
        ("not a token", "x.y.z".to_owned()),
    ];
    for (what, token) in &refusals {
        let refused = create(&env, &app, &body("hooli", CLIENT_ID, token)).await;
        assert_eq!(refused.status, 403, "{what}: {}", refused.body);
        assert_eq!(error_code(&refused), "forbidden", "{what}");
    }
    let used = proof(&signing, PEOPLE, CLIENT_ID);
    let set = env.register(PEOPLE, "custom", &["sub"]).await;
    assert_eq!(set.status, 201, "{}", set.body);
    let spent = env
        .set_sign_in(
            &env.tenant.admin,
            PEOPLE,
            "0oa-acme",
            &proof(&signing, PEOPLE, "0oa-acme"),
        )
        .await;
    assert_eq!(spent.status, 204, "{}", spent.body);
    let held = create(
        &env,
        &app,
        &body("hooli", "0oa-acme", &proof(&signing, PEOPLE, "0oa-acme")),
    )
    .await;
    assert_eq!(held.status, 409, "another tenant's pair: {}", held.body);
    assert_eq!(conflict_reason(&held), "audience_held");
    let first = create(&env, &app, &body("hooli-1", CLIENT_ID, &used)).await;
    assert_eq!(first.status, 201, "{}", first.body);
    let reused = create(&env, &app, &body("hooli-2", CLIENT_ID, &used)).await;
    assert_eq!(reused.status, 403, "a used token: {}", reused.body);

    let restricted = create(
        &env,
        &app,
        &json!({"name": "hooli", "admin": {
            "issuer": PEOPLE, "client_id": "0oa-fresh", "id_token": proof(&signing, PEOPLE, "0oa-fresh"),
            "required_claim": {"claim": "hd", "value": "example.com"}}}),
    )
    .await;
    assert_eq!(
        restricted.status, 403,
        "a proof without the required claim's value: {}",
        restricted.body
    );
    let bare = create(&env, &app, &json!({"name": "hooli"})).await;
    assert_eq!(
        bare.status, 403,
        "a scoped create needs its admin: {}",
        bare.body
    );

    let names = tenant_names(&env).await;
    for name in ["hooli", "hooli-2"] {
        assert!(!names.contains(&name.to_owned()), "no {name}: {names:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_admins_route_binds_by_id_token_for_an_unscoped_token_only() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let tenant = env.tenant.id.clone();
    let path = format!("/admin/v1/tenants/{tenant}/admins");
    let admins = |id_token: String, client_id: &str| json!({"issuer": PEOPLE, "client_id": client_id, "id_token": id_token});
    let every = env
        .server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "all", "scopes": [
                "tenants:read", "tenants:write", "tenants:admins", "tenants:delete",
                "tenant-tokens", "scrub", "usage", "health", "tokens", "audiences:write"]})),
        )
        .await;
    let every = every.json()["token"].as_str().expect("token").to_owned();
    let scoped = env
        .server
        .operator_as(
            &every,
            "POST",
            &path,
            Some(&admins(proof(&signing, PEOPLE, CLIENT_ID), CLIENT_ID)),
        )
        .await;
    assert_eq!(scoped.status, 403, "{}", scoped.body);

    let refusals = [
        (
            "another client id",
            admins(proof(&signing, PEOPLE, "0oa-x"), CLIENT_ID),
        ),
        (
            "an old token",
            admins(
                signed_at(&signing, CLIENT_ID, tokens::now() - 11 * 60, "old-admin"),
                CLIENT_ID,
            ),
        ),
        (
            "a bad signature",
            admins(
                proof(&key(Alg::Es256, "people-1"), PEOPLE, CLIENT_ID),
                CLIENT_ID,
            ),
        ),
    ];
    for (what, request) in &refusals {
        let refused = env.server.operator("POST", &path, Some(request)).await;
        assert_eq!(refused.status, 403, "{what}: {}", refused.body);
    }
    let both = env
        .server
        .operator(
            "POST",
            &path,
            Some(
                &json!({"issuer": PEOPLE, "subject": "x", "client_id": CLIENT_ID,
                         "id_token": proof(&signing, PEOPLE, CLIENT_ID)}),
            ),
        )
        .await;
    assert_eq!(both.status, 400, "one form at a time: {}", both.body);

    let good = proof(&signing, PEOPLE, CLIENT_ID);
    let bound = env
        .server
        .operator("POST", &path, Some(&admins(good.clone(), CLIENT_ID)))
        .await;
    assert_eq!(bound.status, 201, "{}", bound.body);
    let reused = env
        .server
        .operator("POST", &path, Some(&admins(good, CLIENT_ID)))
        .await;
    assert_eq!(reused.status, 403, "a used token: {}", reused.body);
    let config = env
        .server
        .api(
            "",
            "GET",
            &format!("/v1/auth/login-config?tenant={tenant}"),
            None,
        )
        .await;
    assert_eq!(
        config.json()["client_id"],
        CLIENT_ID,
        "the pair is the sign-in"
    );
    let person = tokens::sign(&signing, &tokens::generic(PEOPLE, CLIENT_ID, SUBJECT));
    let session = env.exchange(&person).await;
    assert_eq!(session.status, 200, "{}", session.body);
}

/// The `admin_bound` audit lines of the server log.
fn audit_lines(env: &Env) -> Vec<Value> {
    env.server
        .log()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "admin_bound")
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_operator_route_that_binds_an_administrator_writes_one_audit_line() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with_environment(
        "",
        &[(
            "OXABL_CACHED_SERVER_ADMIN_ON_PUBLIC".to_owned(),
            "true".to_owned(),
        )],
    )
    .await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let made = env
        .server
        .operator(
            "POST",
            "/admin/v1/operator-tokens",
            Some(&json!({"name": "app", "scopes": ["tenants:read", "tenants:write"]})),
        )
        .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let app = made.json()["token"].as_str().expect("token").to_owned();
    let app_id = made.json()["id"].as_str().expect("id").to_owned();

    let good = proof(&signing, PEOPLE, CLIENT_ID);
    let created = env
        .server
        .api(
            &app,
            "POST",
            "/admin/v1/tenants",
            Some(&body("globex", CLIENT_ID, &good)),
        )
        .await;
    assert_eq!(
        created.status, 201,
        "the app creates a tenant on the public listener: {}",
        created.body
    );
    let globex = created.json()["id"].as_str().expect("id").to_owned();
    let retried = env
        .server
        .api(
            &app,
            "POST",
            "/admin/v1/tenants",
            Some(&body("globex", CLIENT_ID, &good)),
        )
        .await;
    assert_eq!(retried.status, 200, "{}", retried.body);
    let lines = audit_lines(&env);
    assert_eq!(
        lines.len(),
        1,
        "one line for the new tenant, none for the retry"
    );
    assert_eq!(lines[0]["tenant"], globex.as_str());
    assert_eq!(lines[0]["via"], "tenant_creation");
    assert_eq!(lines[0]["operator"], app_id.as_str());

    let acme = env.tenant.id.clone();
    let admins = format!("/admin/v1/tenants/{acme}/admins");
    let by_proof =
        |id_token: String| json!({"issuer": PEOPLE, "client_id": "0oa-acme", "id_token": id_token});
    for (what, token) in [
        ("the unscoped token", env.server.operator.clone()),
        ("the app's token", app.clone()),
    ] {
        let refused = env
            .server
            .api(
                &token,
                "POST",
                &admins,
                Some(&by_proof(proof(&signing, PEOPLE, "0oa-acme"))),
            )
            .await;
        assert_eq!(
            refused.status, 403,
            "{what} binds no admin on the public listener: {}",
            refused.body
        );
    }
    let bound = env
        .server
        .operator(
            "POST",
            &admins,
            Some(&by_proof(proof(&signing, PEOPLE, "0oa-acme"))),
        )
        .await;
    assert_eq!(bound.status, 201, "{}", bound.body);
    let again = env
        .server
        .operator(
            "POST",
            &admins,
            Some(&by_proof(proof(&signing, PEOPLE, "0oa-acme"))),
        )
        .await;
    assert_eq!(again.status, 200, "the same subject again: {}", again.body);
    let by_subject = env
        .server
        .operator(
            "POST",
            &admins,
            Some(&json!({"issuer": PEOPLE, "subject": "second-person"})),
        )
        .await;
    assert_eq!(by_subject.status, 201, "{}", by_subject.body);

    let unscoped_id = env
        .server
        .operator("GET", "/admin/v1/operator-tokens", None)
        .await
        .json()["operator_tokens"]
        .as_array()
        .expect("tokens")
        .iter()
        .find(|token| token["scopes"].is_null())
        .expect("the unscoped token")["id"]
        .clone();
    let lines = audit_lines(&env);
    let by_operator: Vec<&Value> = lines
        .iter()
        .filter(|line| line["via"] == "operator")
        .collect();
    assert_eq!(
        by_operator.len(),
        2,
        "one line per new administrator, none for the repeated subject: {lines:?}"
    );
    let principals = [bound.json()["id"].clone(), by_subject.json()["id"].clone()];
    for (line, principal) in by_operator.iter().zip(&principals) {
        assert_eq!(line["tenant"], acme.as_str());
        assert_eq!(&line["principal"], principal);
        assert_eq!(line["operator"], unscoped_id);
    }
    let log = env.server.log();
    for secret in [&app, &env.server.operator, &good] {
        // A JWT is checked by its signature, a prefixed token by its secret after the last `_`.
        // A JWT is not split on `_`: base64url uses it, and a short piece matches by chance.
        let tail = match secret.rsplit_once('.') {
            Some((_, signature)) => signature,
            None => secret.rsplit('_').next().expect("part"),
        };
        assert!(
            tail.len() >= 20,
            "a part long enough to mean a leak: {tail}"
        );
        assert!(!log.contains(tail), "a credential reached the log");
    }
}
