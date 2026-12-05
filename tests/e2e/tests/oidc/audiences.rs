//! Per-issuer audiences: the sign-in issuer accepts the client id of the tenant's IdP
//! registration besides the tenant's default audience, a client id belongs to one tenant
//! at a time, and changing it needs a fresh ID token for the new pair. An `aud` array counts
//! only when `azp` names the client id.

use crate::support::{
    ADDRESSES, Env, REPOSITORY, REPOSITORY_ID, conflict_reason, error_code, key, proof, token_of,
};
use oxabl_cache_e2e::cache_server::{Reply, Tenant};
use oxabl_cache_e2e::idp::code::CodeLogin;
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::{faketime, netns, workdir::TestDir};
use serde_json::{Value, json};
use std::sync::Arc;

const PEOPLE: &str = "https://idp.test/people";
const CLIENT_ID: &str = "0oa-acme-dashboard";
const DAY_SECS: i64 = 24 * 60 * 60;
const ADMIN: &str = "admin-person";
const OTHER_APP: &str = "0oa-acme-mobile";
const PROJECT: &str = "project-acme";

/// Publishes the people issuer's key, registers the issuer for `tenant` and adds an
/// access policy that admits the group `/staff` to read its cache.
async fn people(env: &Env, tenant: &Tenant, signing: &Arc<SigningKey>) {
    env.idp.publish("/people", vec![signing.clone()]);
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
    let policy = env
        .server
        .api(
            &tenant.admin,
            "POST",
            "/v1/tenant/access-policies",
            Some(&json!({
                "name": "staff", "issuer": PEOPLE, "claim": "groups", "value": "/staff",
                "grants": [{"cache": tenant.cache, "scopes": ["read"]}],
            })),
        )
        .await;
    assert_eq!(policy.status, 201, "{}", policy.body);
}

fn person(audience: &str, subject: &str) -> Value {
    let mut claims = tokens::generic(PEOPLE, audience, subject);
    claims["groups"] = json!(["/staff"]);
    claims
}

async fn exchange(env: &Env, tenant: &Tenant, id_token: &str) -> Reply {
    env.exchange_for(&tenant.id, id_token).await
}

fn audiences_of(listed: &Reply, issuer: &str) -> Value {
    listed.json()["issuers"]
        .as_array()
        .expect("issuers")
        .iter()
        .find(|entry| entry["issuer"] == issuer)
        .map_or(Value::Null, |entry| entry["audiences"].clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sign_in_issuer_accepts_its_client_id_and_workloads_keep_the_default() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let github = key(Alg::Rs256, "gh-1");
    let actions = env.github_writer("/actions", github.clone()).await;
    let signing = key(Alg::Es256, "people-1");
    let tenant = &env.tenant;
    people(&env, tenant, &signing).await;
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
    let set = env
        .set_sign_in(
            &tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(set.status, 204, "{}", set.body);

    let listed = env.admin("GET", "/v1/tenant/oidc/issuers", None).await;
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(
        audiences_of(&listed, PEOPLE),
        json!([CLIENT_ID, tenant.audience()]),
        "the sign-in issuer accepts the client id and the default"
    );
    assert_eq!(
        audiences_of(&listed, &actions),
        json!([tenant.audience()]),
        "another issuer accepts the default only"
    );
    let route = format!("/v1/auth/login-config?tenant={}", tenant.id);
    let config = env.server.api("", "GET", &route, None).await;
    assert_eq!(config.status, 200, "{}", config.body);
    assert_eq!(config.json()["client_id"], CLIENT_ID);
    assert_eq!(config.json()["token_endpoint_origin"], "https://idp.test");
    assert_eq!(config.json()["jwks_uri_origin"], "https://idp.test");
    let sign_in = env.admin("GET", "/v1/tenant/sign-in", None).await;
    assert_eq!(
        sign_in.json(),
        json!({
            "issuer": PEOPLE, "client_id": CLIENT_ID, "required_claim": null,
            "clients": {
                "browser": {"client_id": CLIENT_ID},
                "device": {
                    "client_id": CLIENT_ID, "state": "active",
                    "pending_until": null, "secret_set": false,
                },
                "loopback": {
                    "client_id": CLIENT_ID, "state": "active",
                    "pending_until": null, "secret_set": false,
                },
            },
        })
    );

    let workload = tokens::github(
        &actions,
        &tenant.audience(),
        REPOSITORY,
        REPOSITORY_ID,
        "refs/heads/main",
        "cache-writer",
    );
    let ci = env.exchange(&tokens::sign(&github, &workload)).await;
    assert_eq!(
        ci.status, 200,
        "a workload token for the default still works: {}",
        ci.body
    );
    let staff = exchange(
        &env,
        tenant,
        &tokens::sign(&signing, &person(CLIENT_ID, "ana")),
    )
    .await;
    assert_eq!(
        staff.status, 200,
        "a token for the client id signs in: {}",
        staff.body
    );
    let defaulted = exchange(
        &env,
        tenant,
        &tokens::sign(&signing, &person(&tenant.audience(), "ben")),
    )
    .await;
    assert_eq!(
        defaulted.status, 200,
        "the sign-in issuer still accepts the default: {}",
        defaulted.body
    );
    let session = token_of(&staff);
    let info = format!("/v1/caches/{}", tenant.cache);
    assert_eq!(
        env.server.api(&session, "GET", &info, None).await.status,
        200
    );

    let mut misdirected = workload.clone();
    misdirected["aud"] = json!(CLIENT_ID);
    let crossed = env.exchange(&tokens::sign(&github, &misdirected)).await;
    assert_eq!(
        crossed.status, 401,
        "the client id is the sign-in issuer's audience, not every issuer's: {}",
        crossed.body
    );
    let stranger = exchange(
        &env,
        tenant,
        &tokens::sign(&signing, &person("other-app", "ana")),
    )
    .await;
    assert_eq!(stranger.status, 401, "any other audience is refused");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_id_belongs_to_one_tenant_and_stays_reserved_after_its_release() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let other = env.server.tenant("globex").await;
    let signing = key(Alg::Es256, "people-1");
    people(&env, &env.tenant, &signing).await;
    people(&env, &other, &signing).await;
    let held = env
        .set_sign_in(
            &env.tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(held.status, 204, "{}", held.body);

    let taken = env
        .set_sign_in(
            &other.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(taken.status, 409, "another tenant's pair: {}", taken.body);
    assert_eq!(conflict_reason(&taken), "audience_held");
    let crossed = exchange(
        &env,
        &other,
        &tokens::sign(&signing, &person(CLIENT_ID, "ana")),
    )
    .await;
    assert_eq!(
        crossed.status, 401,
        "a token for another tenant's client id does not sign in: {}",
        crossed.body
    );
    let foreign_default = env.tenant.audience();
    let prefixed = env
        .set_sign_in(
            &other.admin,
            PEOPLE,
            &foreign_default,
            &proof(&signing, PEOPLE, &foreign_default),
        )
        .await;
    assert_eq!(
        prefixed.status, 400,
        "another tenant's default audience is reserved: {}",
        prefixed.body
    );

    let cleared = env.admin("DELETE", "/v1/tenant/sign-in", None).await;
    assert_eq!(cleared.status, 204, "{}", cleared.body);
    let reserved = env
        .set_sign_in(
            &other.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(
        reserved.status, 409,
        "a released pair is reserved: {}",
        reserved.body
    );
    assert_eq!(conflict_reason(&reserved), "audience_held");
    let back = env
        .set_sign_in(
            &env.tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(
        back.status, 204,
        "the releasing tenant takes it back: {}",
        back.body
    );

    let removed = env
        .admin(
            "DELETE",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": PEOPLE})),
        )
        .await;
    assert_eq!(removed.status, 204, "{}", removed.body);
    let after_removal = env
        .set_sign_in(
            &other.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(
        after_removal.status, 409,
        "removing the issuer releases the pair into the reservation: {}",
        after_removal.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_released_client_id_is_free_for_another_tenant_after_fourteen_days() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let clock = TestDir::new("clock").expect("clock dir");
    let offset = clock.path().join("offset");
    faketime::set_offset(&offset, "+0");
    let env = Env::with_environment("", &faketime::adjustable(&offset)).await;
    let other = env.server.tenant("globex").await;
    let signing = key(Alg::Es256, "people-1");
    people(&env, &env.tenant, &signing).await;
    people(&env, &other, &signing).await;
    let held = env
        .set_sign_in(
            &env.tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &proof(&signing, PEOPLE, CLIENT_ID),
        )
        .await;
    assert_eq!(held.status, 204, "{}", held.body);
    let cleared = env.admin("DELETE", "/v1/tenant/sign-in", None).await;
    assert_eq!(cleared.status, 204, "{}", cleared.body);

    let at = |days: i64| {
        faketime::set_offset(&offset, &format!("+{}", days * DAY_SECS - 60));
        let mut claims = tokens::generic(PEOPLE, CLIENT_ID, "admin-person");
        let now = tokens::now() + days * DAY_SECS - 60;
        claims["iat"] = json!(now);
        claims["nbf"] = json!(now);
        claims["exp"] = json!(now + 600);
        claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
        tokens::sign(&signing, &claims)
    };
    let early = at(14);
    let still = env
        .set_sign_in(&other.admin, PEOPLE, CLIENT_ID, &early)
        .await;
    assert_eq!(
        still.status, 409,
        "a minute before fourteen days the pair is reserved: {}",
        still.body
    );
    let late = {
        let token = at(14);
        faketime::set_offset(&offset, &format!("+{}", 14 * DAY_SECS + 60));
        token
    };
    let free = env
        .set_sign_in(&other.admin, PEOPLE, CLIENT_ID, &late)
        .await;
    assert_eq!(
        free.status, 204,
        "after fourteen days another tenant may take the pair: {}",
        free.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_race_of_tenants_for_one_client_id_leaves_one() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    let mut rivals = Vec::new();
    for name in ["rival-a", "rival-b", "rival-c", "rival-d"] {
        rivals.push(env.server.tenant(name).await);
    }
    for rival in &rivals {
        people(&env, rival, &signing).await;
    }
    let claim = |rival: &Tenant| {
        let token = proof(&signing, PEOPLE, CLIENT_ID);
        let admin = rival.admin.clone();
        let env = &env;
        async move { env.set_sign_in(&admin, PEOPLE, CLIENT_ID, &token).await }
    };
    let (a, b, c, d) = tokio::join!(
        claim(&rivals[0]),
        claim(&rivals[1]),
        claim(&rivals[2]),
        claim(&rivals[3]),
    );
    let replies = [a, b, c, d];
    let statuses: Vec<u16> = replies.iter().map(|reply| reply.status).collect();
    assert_eq!(
        statuses.iter().filter(|status| **status == 204).count(),
        1,
        "exactly one tenant wins: {statuses:?}"
    );
    assert_eq!(
        statuses.iter().filter(|status| **status == 409).count(),
        rivals.len() - 1,
        "every other tenant gets a conflict: {statuses:?}"
    );
    let mut holders = 0;
    for rival in &rivals {
        let listed = env
            .server
            .api(&rival.admin, "GET", "/v1/tenant/oidc/issuers", None)
            .await;
        let audiences = audiences_of(&listed, PEOPLE);
        if audiences
            .as_array()
            .expect("audiences")
            .contains(&json!(CLIENT_ID))
        {
            holders += 1;
        }
    }
    assert_eq!(holders, 1, "one tenant's issuer accepts the client id");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_entra_issuers_that_name_no_tenant_are_refused() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    for issuer in [
        "https://login.microsoftonline.com/common/v2.0",
        "https://login.microsoftonline.com/organizations/v2.0",
        "https://LOGIN.microsoftonline.com/Common/v2.0/",
        "https://login.microsoftonline.us/organizations",
    ] {
        let refused = env.register(issuer, "custom", &["sub"]).await;
        assert_eq!(refused.status, 400, "{issuer}: {}", refused.body);
        assert!(
            refused.json()["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("name no tenant")),
            "{issuer} is refused for what it is, not for a failed fetch: {}",
            refused.body
        );
    }
    let tenant_issuer =
        "https://login.microsoftonline.com/11111111-2222-3333-4444-555555555555/v2.0";
    let fetched = env.register(tenant_issuer, "custom", &["sub"]).await;
    assert_eq!(fetched.status, 400, "{}", fetched.body);
    assert_eq!(
        fetched.json()["error"]["message"],
        "the issuer could not be verified",
        "a tenant's own Entra ID issuer goes on to the fetch, which fails offline"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setting_the_sign_in_needs_a_fresh_unused_token_for_the_pair() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = key(Alg::Es256, "people-1");
    let tenant = &env.tenant;
    people(&env, tenant, &signing).await;
    let elsewhere = key(Alg::Es256, "other-1");
    env.idp.publish("/other", vec![elsewhere.clone()]);
    let other_issuer = "https://idp.test/other";
    assert_eq!(
        env.register(other_issuer, "custom", &["sub"]).await.status,
        201
    );
    let route = format!("/v1/auth/login-config?tenant={}", tenant.id);

    let missing = env
        .admin(
            "PUT",
            "/v1/tenant/sign-in",
            Some(&json!({"issuer": PEOPLE, "client_id": CLIENT_ID})),
        )
        .await;
    assert_eq!(missing.status, 400, "no token: {}", missing.body);

    let refusals = [
        (
            "another audience",
            proof(&signing, PEOPLE, &tenant.audience()),
        ),
        ("another issuer", proof(&elsewhere, other_issuer, CLIENT_ID)),
        (
            "a key the issuer never published",
            proof(&key(Alg::Es256, "people-1"), PEOPLE, CLIENT_ID),
        ),
        ("an old token", {
            let mut claims = tokens::generic(PEOPLE, CLIENT_ID, "admin-person");
            claims["iat"] = json!(tokens::now() - 11 * 60);
            claims["jti"] = json!("old-one");
            tokens::sign(&signing, &claims)
        }),
    ];
    for (what, token) in &refusals {
        let refused = env
            .set_sign_in(&tenant.admin, PEOPLE, CLIENT_ID, token)
            .await;
        assert_eq!(refused.status, 403, "{what}: {}", refused.body);
        assert_eq!(error_code(&refused), "forbidden", "{what}");
    }
    assert_eq!(
        env.server.api("", "GET", &route, None).await.status,
        404,
        "no refusal set a sign-in"
    );

    let good = proof(&signing, PEOPLE, CLIENT_ID);
    let set = env
        .set_sign_in(&tenant.admin, PEOPLE, CLIENT_ID, &good)
        .await;
    assert_eq!(set.status, 204, "{}", set.body);
    let reused = env
        .set_sign_in(&tenant.admin, PEOPLE, CLIENT_ID, &good)
        .await;
    assert_eq!(reused.status, 403, "a token is used once: {}", reused.body);

    let mut bare = tokens::generic(PEOPLE, &tenant.audience(), "admin-person");
    bare.as_object_mut().expect("object").remove("jti");
    let bare = tokens::sign(&signing, &bare);
    let audience = tenant.audience();
    let first = env
        .set_sign_in(&tenant.admin, PEOPLE, &audience, &bare)
        .await;
    assert_eq!(first.status, 204, "{}", first.body);
    let again = env
        .set_sign_in(&tenant.admin, PEOPLE, &audience, &bare)
        .await;
    assert_eq!(
        again.status, 403,
        "a token without jti is known by its hash: {}",
        again.body
    );
    let config = env.server.api("", "GET", &route, None).await;
    assert_eq!(config.json()["client_id"], audience);
}

/// A person's token with `aud` and `azp` as given; `Value::Null` leaves `azp` out.
fn minted(aud: Value, azp: Value, subject: &str) -> Value {
    let mut claims = person(CLIENT_ID, subject);
    claims["aud"] = aud;
    claims["jti"] = json!(oxabl_cache_e2e::random::hex(16));
    if !azp.is_null() {
        claims["azp"] = azp;
    }
    claims
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_audience_array_signs_in_only_when_azp_names_the_client_id() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let other = env.server.tenant("globex").await;
    let signing = key(Alg::Es256, "people-1");
    let tenant = &env.tenant;
    people(&env, tenant, &signing).await;
    people(&env, &other, &signing).await;
    let project = json!([CLIENT_ID, OTHER_APP, PROJECT]);

    let unnamed = env
        .set_sign_in(
            &tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &tokens::sign(&signing, &minted(project.clone(), Value::Null, ADMIN)),
        )
        .await;
    assert_eq!(
        unnamed.status, 403,
        "a proof whose aud array has no azp proves nothing: {}",
        unnamed.body
    );
    let named = env
        .set_sign_in(
            &tenant.admin,
            PEOPLE,
            CLIENT_ID,
            &tokens::sign(&signing, &minted(project.clone(), json!(CLIENT_ID), ADMIN)),
        )
        .await;
    assert_eq!(
        named.status, 204,
        "a proof whose azp is the client id proves it: {}",
        named.body
    );
    let theirs = env
        .set_sign_in(
            &other.admin,
            PEOPLE,
            OTHER_APP,
            &tokens::sign(&signing, &minted(project.clone(), json!(OTHER_APP), ADMIN)),
        )
        .await;
    assert_eq!(theirs.status, 204, "{}", theirs.body);

    let cases = [
        (
            "an aud array with azp naming the client id",
            project.clone(),
            json!(CLIENT_ID),
            200,
        ),
        (
            "the client id and the default, azp naming the client id",
            json!([CLIENT_ID, tenant.audience()]),
            json!(CLIENT_ID),
            200,
        ),
        ("the client id alone", json!(CLIENT_ID), Value::Null, 200),
        (
            "the client id alone, azp naming it",
            json!(CLIENT_ID),
            json!(CLIENT_ID),
            200,
        ),
        (
            "a one-member array without azp",
            json!([CLIENT_ID]),
            Value::Null,
            200,
        ),
        (
            "an aud array without azp",
            project.clone(),
            Value::Null,
            401,
        ),
        (
            "an aud array whose azp is another application of the project, held by another tenant",
            project.clone(),
            json!(OTHER_APP),
            401,
        ),
        (
            "an azp naming the client id, which aud does not hold",
            json!([OTHER_APP, PROJECT]),
            json!(CLIENT_ID),
            401,
        ),
        (
            "the client id alone, azp naming another client",
            json!(CLIENT_ID),
            json!(OTHER_APP),
            401,
        ),
        (
            "an azp that is not a string",
            json!(CLIENT_ID),
            json!([CLIENT_ID]),
            401,
        ),
        ("an aud that is a number", json!(7), Value::Null, 401),
        (
            "an aud that is an object",
            json!({"aud": CLIENT_ID}),
            Value::Null,
            401,
        ),
        (
            "an aud array with a member that is not a string",
            json!([CLIENT_ID, 7]),
            json!(CLIENT_ID),
            401,
        ),
        ("an empty aud array", json!([]), Value::Null, 401),
    ];
    for (what, aud, azp, status) in cases {
        let reply = exchange(
            &env,
            tenant,
            &tokens::sign(&signing, &minted(aud, azp, "ana")),
        )
        .await;
        assert_eq!(reply.status, status, "{what}: {}", reply.body);
    }
    let elsewhere = exchange(
        &env,
        &other,
        &tokens::sign(&signing, &minted(project, json!(OTHER_APP), "ana")),
    )
    .await;
    assert_eq!(
        elsewhere.status, 200,
        "the token of the other application signs in at the tenant it was issued for: {}",
        elsewhere.body
    );
}
