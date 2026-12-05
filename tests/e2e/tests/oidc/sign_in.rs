//! People sign in through access policies: a claim of the IdP, such as a group, admits
//! them and decides what they may do, with no administrator call per person.

use crate::support::{ADDRESSES, Env, error_code, key, proof, token_of};
use oxabl_cache_e2e::idp::keys::{Alg, SigningKey};
use oxabl_cache_e2e::idp::tokens;
use oxabl_cache_e2e::netns;
use serde_json::{Value, json};

const ISSUER: &str = "https://idp.test/people";

fn person(env: &Env, subject: &str, groups: &[&str]) -> Value {
    let mut claims = tokens::generic(ISSUER, &env.tenant.audience(), subject);
    let object = claims.as_object_mut().expect("object");
    object.insert(
        "preferred_username".into(),
        json!(format!("{subject}.name")),
    );
    object.insert("groups".into(), json!(groups));
    claims
}

async fn people(env: &Env) -> std::sync::Arc<SigningKey> {
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let registered = env.register(ISSUER, "custom", &["sub"]).await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    signing
}

async fn readers_policy(env: &Env, scopes: &[&str]) -> oxabl_cache_e2e::cache_server::Reply {
    env.admin(
        "POST",
        "/v1/tenant/access-policies",
        Some(&json!({
            "name": "readers",
            "issuer": ISSUER,
            "claim": "groups",
            "value": "/oxabl-readers",
            "grants": [{"cache": env.tenant.cache, "scopes": scopes}],
        })),
    )
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_in_the_group_reads_at_first_sign_in_and_loses_it_with_the_group() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = people(&env).await;
    let made = readers_policy(&env, &["read"]).await;
    assert_eq!(made.status, 201, "{}", made.body);
    assert_eq!(
        readers_policy(&env, &["read"]).await.status,
        200,
        "the same policy again"
    );
    assert_eq!(
        readers_policy(&env, &["read", "write:personal"])
            .await
            .status,
        409,
        "another policy under the same name"
    );
    let cache = env.tenant.cache.clone();
    let info = format!("/v1/caches/{cache}");

    let alice = env
        .exchange(&tokens::sign(
            &signing,
            &person(&env, "alice", &["/staff", "/oxabl-readers"]),
        ))
        .await;
    assert_eq!(
        alice.status, 200,
        "a member of the group signs in: {}",
        alice.body
    );
    assert_eq!(
        alice.json()["grants"],
        json!([{"cache": cache, "scopes": ["read"]}])
    );
    let session = token_of(&alice);
    assert_eq!(
        env.server.api(&session, "GET", &info, None).await.status,
        200,
        "she reads"
    );

    let users = env.admin("GET", "/v1/tenant/users", None).await;
    assert_eq!(users.status, 200, "{}", users.body);
    let listed = users.body.matches("alice.name").count();
    assert_eq!(
        listed, 1,
        "she is registered once, labelled by preferred_username: {}",
        users.body
    );

    let again = env
        .exchange(&tokens::sign(
            &signing,
            &person(&env, "alice", &["/oxabl-readers"]),
        ))
        .await;
    assert_eq!(again.status, 200, "{}", again.body);
    let users = env.admin("GET", "/v1/tenant/users", None).await;
    assert_eq!(
        users.body.matches("alice.name").count(),
        1,
        "a second sign-in registers no one new"
    );

    let left = env
        .exchange(&tokens::sign(&signing, &person(&env, "alice", &["/staff"])))
        .await;
    assert_eq!(
        left.status, 200,
        "a registered user still signs in: {}",
        left.body
    );
    assert_eq!(
        left.json()["grants"],
        json!([]),
        "out of the group, the read is gone"
    );
    let stale = token_of(&left);
    assert_eq!(env.server.api(&stale, "GET", &info, None).await.status, 403);

    let bob = env
        .exchange(&tokens::sign(&signing, &person(&env, "bob", &["/staff"])))
        .await;
    assert_eq!(
        bob.status, 401,
        "outside every policy, a stranger is not admitted"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn manual_grants_survive_and_disabled_people_stay_out() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let signing = people(&env).await;
    assert_eq!(readers_policy(&env, &["read"]).await.status, 201);
    let cache = env.tenant.cache.clone();

    let first = env
        .exchange(&tokens::sign(
            &signing,
            &person(&env, "carol", &["/oxabl-readers"]),
        ))
        .await;
    assert_eq!(first.status, 200, "{}", first.body);
    let users = env.admin("GET", "/v1/tenant/users", None).await.json();
    let carol = users["users"]
        .as_array()
        .expect("users")
        .iter()
        .find(|user| user["subject"] == "carol")
        .expect("carol is registered")["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let granted = env
        .admin(
            "PUT",
            "/v1/tenant/grants",
            Some(&json!({"principal": carol, "cache": cache, "scopes": ["write:personal"]})),
        )
        .await;
    assert!(granted.status < 300, "{}", granted.body);

    let both = env
        .exchange(&tokens::sign(
            &signing,
            &person(&env, "carol", &["/oxabl-readers"]),
        ))
        .await;
    assert_eq!(
        both.json()["grants"],
        json!([{"cache": cache, "scopes": ["read", "write:personal"]}]),
        "the manual grant and the policy's add up"
    );
    let manual = env
        .exchange(&tokens::sign(&signing, &person(&env, "carol", &[])))
        .await;
    assert_eq!(
        manual.json()["grants"],
        json!([{"cache": cache, "scopes": ["write:personal"]}]),
        "out of the group, the manual grant stays"
    );

    let disabled = env
        .admin("DELETE", &format!("/v1/tenant/users/{carol}"), None)
        .await;
    assert!(disabled.status < 300, "{}", disabled.body);
    let refused = env
        .exchange(&tokens::sign(
            &signing,
            &person(&env, "carol", &["/oxabl-readers"]),
        ))
        .await;
    assert_eq!(
        refused.status, 401,
        "a disabled user is not re-admitted by the group"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_policy_grants_reading_and_personal_writes_only_and_keeps_no_value() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    people(&env).await;
    for scopes in [&["write:trusted"][..], &["cache:admin"], &["tenant:admin"]] {
        let refused = readers_policy(&env, scopes).await;
        assert_eq!(refused.status, 400, "{scopes:?}: {}", refused.body);
    }
    let unregistered = env
        .admin(
            "POST",
            "/v1/tenant/access-policies",
            Some(&json!({
                "name": "elsewhere", "issuer": "https://idp.test/other", "claim": "groups",
                "value": "x", "grants": [{"cache": env.tenant.cache, "scopes": ["read"]}],
            })),
        )
        .await;
    assert_eq!(unregistered.status, 400, "the issuer must be registered");
    assert_eq!(readers_policy(&env, &["read"]).await.status, 201);

    let listed = env.admin("GET", "/v1/tenant/access-policies", None).await;
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(listed.json()["policies"][0]["claim"], "groups");
    assert!(
        !listed.body.contains("/oxabl-readers"),
        "the list shows no value"
    );
    let database = env.server.database_bytes();
    let needle = b"/oxabl-readers";
    assert!(
        !database.windows(needle.len()).any(|w| w == needle),
        "the database holds no claim value"
    );

    let deleted = env
        .admin(
            "DELETE",
            "/v1/tenant/access-policies",
            Some(&json!({"name": "readers"})),
        )
        .await;
    assert_eq!(deleted.status, 204, "{}", deleted.body);
    let listed = env.admin("GET", "/v1/tenant/access-policies", None).await;
    assert_eq!(listed.json()["policies"], json!([]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_login_config_names_the_sign_in_issuer_once_it_is_set() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let route = format!("/v1/auth/login-config?tenant={}", env.tenant.id);
    let before = env.server.api("", "GET", &route, None).await;
    assert_eq!(before.status, 404, "no sign-in yet: {}", before.body);

    let audience = env.tenant.audience();
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);
    let unregistered = env
        .set_sign_in(
            &env.tenant.admin,
            ISSUER,
            &audience,
            &proof(&signing, ISSUER, &audience),
        )
        .await;
    assert_eq!(
        unregistered.status, 400,
        "the issuer must be registered first"
    );
    let registered = env.register(ISSUER, "custom", &["sub"]).await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    let set = env
        .set_sign_in(
            &env.tenant.admin,
            ISSUER,
            &audience,
            &proof(&signing, ISSUER, &audience),
        )
        .await;
    assert_eq!(set.status, 204, "{}", set.body);

    let config = env.server.api("", "GET", &route, None).await;
    assert_eq!(config.status, 200, "{}", config.body);
    assert_eq!(
        config.json(),
        json!({
            "tenant": env.tenant.id,
            "issuer": ISSUER,
            "client_id": audience,
            "scopes": ["openid", "profile", "email"],
            "token_endpoint_origin": null,
            "jwks_uri_origin": "https://idp.test",
            "clients": {
                "browser": {"client_id": audience},
                "device": {"client_id": audience, "state": "active"},
                "loopback": {"client_id": audience, "state": "active"},
            },
        }),
        "without a client id of its own the tenant's default is the client id"
    );
    let unknown = env
        .server
        .api(
            "",
            "GET",
            "/v1/auth/login-config?tenant=t_aaaaaaaaaaaaaaaaaaaaaaaaaa",
            None,
        )
        .await;
    assert_eq!(
        unknown.status, 404,
        "an unknown tenant answers like one without sign-in"
    );

    let removed = env
        .admin(
            "DELETE",
            "/v1/tenant/oidc/issuers",
            Some(&json!({"issuer": ISSUER})),
        )
        .await;
    assert_eq!(removed.status, 204, "{}", removed.body);
    let after = env.server.api("", "GET", &route, None).await;
    assert_eq!(after.status, 404, "removing the issuer removes the sign-in");
}

const SINGLE: &str = "
[tenancy]
mode = \"single\"
admin_issuer = \"https://idp.test/people\"
admin_value = \"/oxabl-admins\"
";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_tenant_server_needs_no_tenant_id_and_takes_its_admins_from_the_idp() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::with(SINGLE).await;
    let signing = key(Alg::Es256, "people-1");
    env.idp.publish("/people", vec![signing.clone()]);

    let config = env
        .server
        .api("", "GET", "/v1/auth/login-config", None)
        .await;
    assert_eq!(config.status, 200, "{}", config.body);
    let tenant = config.json()["tenant"].as_str().expect("tenant").to_owned();
    assert_eq!(config.json()["issuer"], ISSUER);
    let tenants = env.server.operator("GET", "/admin/v1/tenants", None).await;
    let defaults = tenants.body.matches("\"default\"").count();
    assert_eq!(
        defaults, 1,
        "init and serve made one tenant between them: {}",
        tenants.body
    );

    let audience = format!("oxabl-cache:{tenant}");
    let token = |subject: &str, groups: &[&str]| {
        let mut claims = tokens::generic(ISSUER, &audience, subject);
        claims
            .as_object_mut()
            .expect("object")
            .insert("groups".into(), json!(groups));
        tokens::sign(&signing, &claims)
    };
    let server = &env.server;
    let exchange = |id_token: String| async move {
        server
            .api(
                "",
                "POST",
                "/v1/auth/oidc",
                Some(&json!({"id_token": id_token})),
            )
            .await
    };

    let admin = exchange(token("dana", &["/oxabl-admins"])).await;
    assert_eq!(admin.status, 200, "{}", admin.body);
    assert_eq!(
        admin.json()["grants"],
        json!([{"cache": null, "scopes": ["tenant:admin"]}]),
        "the admin group makes a tenant administrator"
    );
    let caches = env
        .server
        .api(&token_of(&admin), "GET", "/v1/tenant/caches", None)
        .await;
    assert_eq!(caches.status, 200, "{}", caches.body);

    let demoted = exchange(token("dana", &[])).await;
    assert_eq!(demoted.status, 200, "{}", demoted.body);
    assert_eq!(
        demoted.json()["grants"],
        json!([]),
        "out of the group, no longer an admin"
    );
    let caches = env
        .server
        .api(&token_of(&demoted), "GET", "/v1/tenant/caches", None)
        .await;
    assert_eq!(caches.status, 403);

    let stranger = exchange(token("erin", &["/staff"])).await;
    assert_eq!(stranger.status, 401, "neither admin nor in a policy");

    assert_eq!(env.register(ISSUER, "custom", &["sub"]).await.status, 201);
    let mut elsewhere = tokens::generic(ISSUER, &env.tenant.audience(), "dana");
    elsewhere
        .as_object_mut()
        .expect("object")
        .insert("groups".into(), json!(["/oxabl-admins"]));
    let other = env.exchange(&tokens::sign(&signing, &elsewhere)).await;
    assert_eq!(
        other.status, 401,
        "the admin rule holds for the single tenant only: {}",
        other.body
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multi_tenant_server_needs_the_tenant_id() {
    if !netns::enter(&ADDRESSES) {
        return;
    }
    let env = Env::start().await;
    let config = env
        .server
        .api("", "GET", "/v1/auth/login-config", None)
        .await;
    assert_eq!(
        (config.status, error_code(&config).as_str()),
        (400, "bad_request"),
        "login-config without a tenant: {}",
        config.body
    );
    assert!(
        config.body.contains("tenant is required"),
        "{}",
        config.body
    );
    let exchange = env
        .server
        .api(
            "",
            "POST",
            "/v1/auth/oidc",
            Some(&json!({"id_token": "x.y.z"})),
        )
        .await;
    assert_eq!(exchange.status, 400, "{}", exchange.body);
}
