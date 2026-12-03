//! The required claim of an issuer: every token of the issuer must carry it for the
//! tenant, checked before workload policies, access policies and the user lookup. A
//! shared issuer cannot be registered, made the sign-in or create a tenant without one.

use crate::support::{ADDRESSES, Env, error_code, key, token_of};
use oxabl_cache_e2e::cache_server::Reply;
use oxabl_cache_e2e::idp::code::CodeLogin;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

const SHARED: &str = "https://idp.test/shared";
const DEDICATED: &str = "https://idp.test/people";
const CLIENT_ID: &str = "0oa-acme-dashboard";
const SHARED_CONFIG: &str = "shared_issuers = [\"https://idp.test/shared\"]";

fn org(value: &str) -> Value {
    json!({"claim": "hd", "value": value})
}

/// A token of `issuer` for `audience` with `extra` claims and a `jti` of its own.
fn token(
    signing: &SigningKey,
    issuer: &str,
    audience: &str,
    subject: &str,
    extra: Value,
) -> String {
    let mut claims = tokens::generic(issuer, audience, subject);
    let object = claims.as_object_mut().expect("object");
    object.insert("jti".into(), json!(oxabl_cache_e2e::random::hex(16)));
    object.extend(extra.as_object().expect("object").clone());
    tokens::sign(signing, &claims)
}

async fn register(env: &Env, issuer: &str, required_claim: Option<Value>) -> Reply {
    let mut body = json!({"issuer": issuer, "shape": "custom", "id_claims": ["sub"]});
    if let Some(claim) = required_claim {
        body["required_claim"] = claim;
    }
    env.admin("POST", "/v1/tenant/oidc/issuers", Some(&body))
        .await
}

async fn put_sign_in(
    env: &Env,
    issuer: &str,
    id_token: &str,
    required_claim: Option<Value>,
) -> Reply {
    let mut body = json!({"issuer": issuer, "client_id": CLIENT_ID, "id_token": id_token});
    if let Some(claim) = required_claim {
        body["required_claim"] = claim;
    }
    env.admin("PUT", "/v1/tenant/sign-in", Some(&body)).await
}

/// The stable code of a refusal that has one.
fn reason(reply: &Reply) -> Value {
    reply.json()["error"]["reason"].clone()
}

async fn sign_in_answer(env: &Env) -> Reply {
    let found = env.admin("GET", "/v1/tenant/sign-in", None).await;
    assert!(matches!(found.status, 200 | 404), "{}", found.body);
    found
}

async fn sign_in_issuer(env: &Env) -> Value {
    let found = sign_in_answer(env).await;
    if found.status == 404 {
        return Value::Null;
    }
    found.json()["issuer"].clone()
}

async fn listed(env: &Env, issuer: &str) -> Value {
    let issuers = env.admin("GET", "/v1/tenant/oidc/issuers", None).await;
    assert_eq!(issuers.status, 200, "{}", issuers.body);
    issuers.json()["issuers"]
        .as_array()
        .expect("issuers")
        .iter()
        .find(|found| found["issuer"] == issuer)
        .cloned()
        .unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_issuer_needs_a_required_claim_that_its_proof_carries_and_keeps_it() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with(SHARED_CONFIG).await;
    let signing = key(Alg::Es256, "shared-1");
    env.idp.publish("/shared", vec![signing.clone()]);

    for spelling in [SHARED, "HTTPS://IDP.TEST/shared/"] {
        let bare = register(&env, spelling, None).await;
        assert_eq!(
            (bare.status, error_code(&bare).as_str()),
            (400, "bad_request"),
            "a shared issuer without required_claim, as {spelling}: {}",
            bare.body
        );
        assert!(bare.body.contains("shared issuer"), "{}", bare.body);
        assert_eq!(
            reason(&bare),
            "required_claim_needed",
            "a shared issuer without a claim has a stable code, as {spelling}: {}",
            bare.body
        );
    }
    let builtin = register(&env, "https://accounts.google.com/", None).await;
    assert_eq!(
        builtin.status, 400,
        "a built-in shared issuer without required_claim: {}",
        builtin.body
    );
    assert_eq!(
        reason(&builtin),
        "required_claim_needed",
        "{}",
        builtin.body
    );
    let malformed = register(&env, SHARED, Some(org(""))).await;
    assert_eq!(malformed.status, 400, "an empty value: {}", malformed.body);
    assert_eq!(
        reason(&malformed),
        Value::Null,
        "another 400 does not claim the code: {}",
        malformed.body
    );
    assert_eq!(listed(&env, SHARED).await, Value::Null, "nothing is stored");
    let by_subject = env
        .server
        .operator(
            "POST",
            &format!("/admin/v1/tenants/{}/admins", env.tenant.id),
            Some(&json!({"issuer": SHARED, "subject": "dana"})),
        )
        .await;
    assert_eq!(
        by_subject.status, 400,
        "an operator names no admin at a shared issuer the tenant has not registered: {}",
        by_subject.body
    );
    assert_eq!(
        reason(&by_subject),
        "required_claim_needed",
        "{}",
        by_subject.body
    );

    let registered = register(&env, SHARED, Some(org("acme.example"))).await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    assert_eq!(registered.json()["required_claim"], json!({"claim": "hd"}));
    assert!(
        !registered.body.contains("acme.example"),
        "the value is never shown: {}",
        registered.body
    );
    let again = register(&env, SHARED, Some(org("acme.example"))).await;
    assert_eq!(
        again.status, 200,
        "the identical registration: {}",
        again.body
    );
    let other = register(&env, SHARED, Some(org("globex.example"))).await;
    assert_eq!(other.status, 409, "another required claim: {}", other.body);

    let cleared = put_sign_in(
        &env,
        SHARED,
        &token(
            &signing,
            SHARED,
            CLIENT_ID,
            "dana",
            json!({"hd": "acme.example"}),
        ),
        Some(Value::Null),
    )
    .await;
    assert_eq!(
        cleared.status, 400,
        "a shared issuer's required claim cannot be cleared: {}",
        cleared.body
    );
    assert_eq!(
        reason(&cleared),
        "required_claim_needed",
        "clearing a shared issuer's claim has the stable code: {}",
        cleared.body
    );
    let lacking = put_sign_in(
        &env,
        SHARED,
        &token(&signing, SHARED, CLIENT_ID, "dana", json!({})),
        None,
    )
    .await;
    assert_eq!(
        lacking.status, 403,
        "a proof without the stored claim: {}",
        lacking.body
    );
    let elsewhere = put_sign_in(
        &env,
        SHARED,
        &token(
            &signing,
            SHARED,
            CLIENT_ID,
            "dana",
            json!({"hd": "acme.example"}),
        ),
        Some(org("globex.example")),
    )
    .await;
    assert_eq!(
        elsewhere.status, 403,
        "a proof without the new claim's value: {}",
        elsewhere.body
    );
    assert_eq!(sign_in_issuer(&env).await, Value::Null, "no sign-in is set");

    let proven = put_sign_in(
        &env,
        SHARED,
        &token(
            &signing,
            SHARED,
            CLIENT_ID,
            "dana",
            json!({"hd": "acme.example"}),
        ),
        None,
    )
    .await;
    assert_eq!(proven.status, 204, "{}", proven.body);
    assert_eq!(sign_in_issuer(&env).await, SHARED);
    let shown = sign_in_answer(&env).await;
    assert_eq!(
        shown.json()["required_claim"],
        json!({"claim": "hd"}),
        "the sign-in names the claim: {}",
        shown.body
    );
    assert!(
        !shown.body.contains("acme.example"),
        "and never its value: {}",
        shown.body
    );

    let person = |hd: Option<&str>| {
        let extra = hd.map_or_else(|| json!({}), |hd| json!({"hd": hd}));
        token(&signing, SHARED, CLIENT_ID, "dana", extra)
    };
    let user = env
        .admin(
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": SHARED, "subject": "dana", "label": "dana"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    let globex = env.exchange(&person(Some("globex.example"))).await;
    assert_eq!(
        globex.status, 401,
        "a registered user's token from another organization: {}",
        globex.body
    );
    let acme = env.exchange(&person(Some("acme.example"))).await;
    assert_eq!(
        acme.status, 200,
        "the elsewhere PUT left the stored claim as it was: {}",
        acme.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_without_the_required_value_is_refused_even_after_a_broad_policy() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with(SHARED_CONFIG).await;
    let signing = key(Alg::Es256, "shared-1");
    env.idp.publish("/shared", vec![signing.clone()]);
    let registered = register(&env, SHARED, Some(org("acme.example"))).await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    let broad = env
        .admin(
            "POST",
            "/v1/tenant/access-policies",
            Some(&json!({
                "name": "everyone", "issuer": SHARED, "claim": "email_verified",
                "value": "true",
                "grants": [{"cache": env.tenant.cache, "scopes": ["read"]}],
            })),
        )
        .await;
    assert_eq!(broad.status, 201, "{}", broad.body);
    let audience = env.tenant.audience();
    let person = |subject: &str, extra: Value| {
        let mut claims = json!({"email_verified": true});
        claims
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        token(&signing, SHARED, &audience, subject, claims)
    };

    for (why, extra) in [
        ("another organization", json!({"hd": "globex.example"})),
        ("no organization", json!({})),
        ("the value in another claim", json!({"tid": "acme.example"})),
    ] {
        let refused = env.exchange(&person("erin", extra)).await;
        assert_eq!(
            refused.status, 401,
            "{why}, despite the broad policy: {}",
            refused.body
        );
    }
    let users = env.admin("GET", "/v1/tenant/users", None).await;
    assert!(
        !users.body.contains("erin"),
        "a refused token registers nobody: {}",
        users.body
    );

    let admitted = env
        .exchange(&person("dana", json!({"hd": "acme.example"})))
        .await;
    assert_eq!(admitted.status, 200, "{}", admitted.body);
    let session = token_of(&admitted);
    let descriptor = "oxabl-cache-member-1qwertyuiopasdfghjklzxcvbnm0123456789";
    let nonce = join_nonce(&env.tenant.cache, descriptor);
    let file = |extra: Value| {
        let mut claims = json!({"nonce": nonce});
        claims
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        let id_token = person("dana", claims);
        let route = format!("/v1/caches/{}/join-requests", env.tenant.cache);
        let session = session.clone();
        let server = &env.server;
        async move {
            server
                .api(
                    &session,
                    "POST",
                    &route,
                    Some(&json!({"descriptor": descriptor, "id_token": id_token})),
                )
                .await
        }
    };
    let unbound = file(json!({"hd": "globex.example"})).await;
    assert_eq!(
        unbound.status, 403,
        "a join token without the required value: {}",
        unbound.body
    );
    let filed = file(json!({"hd": "acme.example"})).await;
    assert_eq!(filed.status, 201, "{}", filed.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dedicated_issuer_works_without_a_required_claim_and_may_take_and_drop_one() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with(SHARED_CONFIG).await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    env.idp.code(
        "/people",
        CodeLogin {
            client_id: CLIENT_ID.to_owned(),
            key: signing.clone(),
            subject: "unused".to_owned(),
            claims: json!({}),
            nonce_override: None,
        },
    );
    let registered = register(&env, DEDICATED, None).await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    assert_eq!(registered.json()["required_claim"], Value::Null);
    let issuer = listed(&env, DEDICATED).await;
    assert_eq!(
        (&issuer["token_endpoint_origin"], &issuer["jwks_uri_origin"]),
        (&json!("https://idp.test"), &json!("https://idp.test")),
        "the issuers list names the origins a browser talks to: {issuer}"
    );
    let proof = |extra: Value| token(&signing, DEDICATED, CLIENT_ID, "dana", extra);
    let set = put_sign_in(&env, DEDICATED, &proof(json!({})), None).await;
    assert_eq!(set.status, 204, "{}", set.body);
    let shown = sign_in_answer(&env).await;
    assert_eq!(
        shown.json()["required_claim"],
        Value::Null,
        "no claim: {}",
        shown.body
    );
    let user = env
        .admin(
            "POST",
            "/v1/tenant/users",
            Some(&json!({"issuer": DEDICATED, "subject": "dana", "label": "dana"})),
        )
        .await;
    assert_eq!(user.status, 201, "{}", user.body);
    let plain = env.exchange(&proof(json!({}))).await;
    assert_eq!(plain.status, 200, "no required claim: {}", plain.body);

    let restricted = put_sign_in(
        &env,
        DEDICATED,
        &proof(json!({"hd": "acme.example"})),
        Some(org("acme.example")),
    )
    .await;
    assert_eq!(restricted.status, 204, "{}", restricted.body);
    assert_eq!(
        listed(&env, DEDICATED).await["required_claim"],
        json!({"claim": "hd"}),
        "the sign-in PUT stores the claim"
    );
    let shown = sign_in_answer(&env).await;
    assert_eq!(
        shown.json()["required_claim"],
        json!({"claim": "hd"}),
        "{}",
        shown.body
    );
    assert!(!shown.body.contains("acme.example"), "{}", shown.body);
    let refused = env.exchange(&proof(json!({}))).await;
    assert_eq!(
        refused.status, 401,
        "now the claim is required: {}",
        refused.body
    );

    let dropped = put_sign_in(&env, DEDICATED, &proof(json!({})), Some(Value::Null)).await;
    assert_eq!(
        dropped.status, 204,
        "a dedicated issuer may drop its claim: {}",
        dropped.body
    );
    assert_eq!(
        listed(&env, DEDICATED).await["required_claim"],
        Value::Null,
        "the null PUT removes it"
    );
    let shown = sign_in_answer(&env).await;
    assert_eq!(
        shown.json()["required_claim"],
        Value::Null,
        "{}",
        shown.body
    );
    let again = env.exchange(&proof(json!({}))).await;
    assert_eq!(again.status, 200, "{}", again.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tenant_on_a_shared_issuer_is_born_with_a_required_claim_its_proof_carries() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with(SHARED_CONFIG).await;
    let signing = key(Alg::Es256, "shared-1");
    env.idp.publish("/shared", vec![signing.clone()]);
    let create = |name: &str, id_token: String, required_claim: Option<Value>| {
        let mut admin = json!({"issuer": SHARED, "client_id": CLIENT_ID, "id_token": id_token});
        if let Some(claim) = required_claim {
            admin["required_claim"] = claim;
        }
        let body = json!({"name": name, "admin": admin});
        let server = &env.server;
        async move {
            server
                .operator("POST", "/admin/v1/tenants", Some(&body))
                .await
        }
    };
    let acme = || {
        token(
            &signing,
            SHARED,
            CLIENT_ID,
            "dana",
            json!({"hd": "acme.example"}),
        )
    };

    let bare = create("globex", acme(), None).await;
    assert_eq!(bare.status, 400, "no required claim: {}", bare.body);
    assert_eq!(reason(&bare), "required_claim_needed", "{}", bare.body);
    let lacking = create(
        "globex",
        token(&signing, SHARED, CLIENT_ID, "dana", json!({})),
        Some(org("acme.example")),
    )
    .await;
    assert_eq!(
        lacking.status, 403,
        "a proof without the value: {}",
        lacking.body
    );
    let tenants = env.server.operator("GET", "/admin/v1/tenants", None).await;
    assert!(
        !tenants.body.contains("globex"),
        "a refused creation stores nothing: {}",
        tenants.body
    );

    let created = create("globex", acme(), Some(org("acme.example"))).await;
    assert_eq!(created.status, 201, "{}", created.body);
    let tenant = created.json()["id"].as_str().expect("id").to_owned();
    let other_org = env
        .exchange_for(
            &tenant,
            &token(
                &signing,
                SHARED,
                CLIENT_ID,
                "dana",
                json!({"hd": "globex.example"}),
            ),
        )
        .await;
    assert_eq!(
        other_org.status, 401,
        "the first admin's token from another organization: {}",
        other_org.body
    );
    let session = env.exchange_for(&tenant, &acme()).await;
    assert_eq!(session.status, 200, "{}", session.body);
    let issuers = env
        .server
        .api(&token_of(&session), "GET", "/v1/tenant/oidc/issuers", None)
        .await;
    assert_eq!(
        issuers.json()["issuers"][0]["required_claim"],
        json!({"claim": "hd"}),
        "{}",
        issuers.body
    );
}

/// The documented join nonce: hex BLAKE3 of the domain, the cache id's 16 bytes and the
/// descriptor.
fn join_nonce(cache: &str, descriptor: &str) -> String {
    const ALPHABET: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let body = cache.strip_prefix("c_").expect("a cache id");
    let bits: Vec<u8> = body
        .bytes()
        .flat_map(|c| {
            let value = ALPHABET.iter().position(|a| *a == c).expect("base32");
            (0..5).rev().map(move |shift| ((value >> shift) & 1) as u8)
        })
        .collect();
    let bytes: Vec<u8> = bits[bits.len() % 8..]
        .chunks(8)
        .map(|byte| byte.iter().fold(0u8, |acc, bit| (acc << 1) | bit))
        .collect();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"oxabl-cache v1 join");
    hasher.update(&bytes);
    hasher.update(descriptor.as_bytes());
    hasher.finalize().to_hex().to_string()
}
