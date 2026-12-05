//! The typed client against answers recorded from a real cache server.

use std::time::{Duration, Instant};

use crate::recorded::{Recorded, SERVER, cache_client, context, member, server};
use app::cache::{
    AdminClient, AdminProof, ClientSecret, Error, Flow, FlowSet, FlowState, JoinDecision, Limits, NamedClients,
    NewAccessPolicy, NewFlowClient, NewSignIn, NewTenant, PolicyGrant, SecretChange, SessionToken, TenantId,
};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use serde_json::json;

const USER_AGENT: &str = concat!("oxabl-cache-app/", env!("CARGO_PKG_VERSION"));

/// The request carries the member's token, the app's name and nothing the server did not ask for.
fn sent_by_member(request: &Request, token: &SessionToken) -> bool {
    request.has_header("authorization", &format!("Bearer {}", token.expose()))
        && request.has_header("user-agent", USER_AGENT)
}

#[laravel::test]
async fn sign_in_reads_the_login_config_and_exchanges_an_id_token(_app: Application) {
    let ctx = context();
    let client = cache_client();

    let recorded = Recorded::load("login_config.200");
    let http = recorded.serve();
    let config = client.login_config(Some(&ctx.tenant)).await.expect("login config");
    assert_eq!(config.tenant, ctx.tenant);
    assert_eq!(config.issuer, ctx.issuer);
    assert_eq!(config.client_id, ctx.client_id);
    assert_eq!(config.scopes, ["openid", "profile", "email"]);
    assert_eq!(config.token_endpoint_origin.as_deref(), Some("https://idp.test"));
    assert_eq!(config.jwks_uri_origin.as_deref(), Some("https://idp.test"));
    http.assert_sent(|request| {
        recorded.matches(request)
            && request.header("authorization").is_none()
            && request.has_header("user-agent", USER_AGENT)
    });
    drop(http);

    let http = Recorded::load("login_config.404").serve();
    let missing = client
        .login_config(Some(&ctx.tenant))
        .await
        .expect_err("no sign-in yet");
    assert!(missing.is_not_found(), "{missing:?}");
    drop(http);

    let recorded = Recorded::load("exchange.200");
    let http = recorded.serve();
    let session = client
        .exchange(Some(&ctx.tenant), "header.claims.signature")
        .await
        .expect("a session");
    assert_eq!(session.token.expose(), "oxs_recorded_session_placeholder");
    assert!(session.expires_at > 0);
    assert_eq!(session.grants.len(), 1);
    assert_eq!(session.grants[0].cache.as_ref(), Some(&ctx.cache));
    http.assert_sent(|request| {
        recorded.matches(request)
            && request.header("authorization").is_none()
            && request.data() == json!({"tenant": ctx.tenant.as_str(), "id_token": "header.claims.signature"})
    });
}

#[laravel::test]
async fn a_refused_id_token_and_a_revoked_session_are_unauthenticated(_app: Application) {
    let client = cache_client();

    let http = Recorded::load("exchange.401").serve();
    let refused = client.exchange(Some(&context().tenant), "forged").await;
    assert_eq!(refused.expect_err("a refused token"), Error::Unauthenticated);
    drop(http);

    let http = Recorded::load("me.401").serve();
    assert_eq!(
        client.me(&member()).await.expect_err("a revoked session"),
        Error::Unauthenticated
    );
    drop(http);

    let recorded = Recorded::load("sign_out.204");
    let http = recorded.serve();
    client.sign_out(&member()).await.expect("signed out");
    http.assert_sent(|request| recorded.matches(request) && sent_by_member(request, &member()));
}

#[laravel::test]
async fn a_single_tenant_sign_in_names_no_tenant(_app: Application) {
    let http = client::fake()
        .with(
            &format!("{SERVER}/v1/auth/login-config"),
            Recorded::load("login_config.200").response(),
        )
        .with(
            &format!("{SERVER}/v1/auth/oidc"),
            Recorded::load("exchange.200").response(),
        )
        .prevent_stray_requests();
    let client = cache_client();

    client.login_config(None).await.expect("login config");
    client
        .exchange(None, "header.claims.signature")
        .await
        .expect("a session");

    http.assert_sent(|request| request.url() == format!("{SERVER}/v1/auth/login-config"));
    http.assert_sent(|request| request.data() == json!({"id_token": "header.claims.signature"}));
}

#[laravel::test]
async fn the_caches_page_reads_the_member_and_the_tenants_caches(_app: Application) {
    let ctx = context();
    let client = cache_client();

    let recorded = Recorded::load("me.200");
    let http = recorded.serve();
    let me = client.me(&member()).await.expect("me");
    assert_eq!(me.tenant, ctx.tenant);
    assert!(!me.tenant_admin);
    assert_eq!(me.caches.len(), 1);
    assert_eq!(me.caches[0].id, ctx.cache);
    assert_eq!(me.caches[0].scopes, ["read"]);
    http.assert_sent(|request| recorded.matches(request) && sent_by_member(request, &member()));
    drop(http);

    let http = Recorded::load("tenant_caches.200").serve();
    let caches = client.tenant_caches(&member()).await.expect("caches");
    assert_eq!(caches.len(), 1);
    assert_eq!(caches[0].id, ctx.cache);
    assert_eq!(caches[0].display_name, "codebase");
    drop(http);

    let _http = Recorded::load("tenant_caches.403").serve();
    let refused = client
        .tenant_caches(&member())
        .await
        .expect_err("not a tenant administrator");
    assert!(refused.is_forbidden(), "{refused:?}");
}

#[laravel::test]
async fn the_cache_page_reads_the_cache_and_the_tenants_lists(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();

    let http = Recorded::load("cache.200").serve();
    let info = client.cache(&token, &ctx.cache).await.expect("cache");
    assert_eq!(info.id, ctx.cache);
    assert_eq!(info.store.kind, "fs");
    assert_eq!(info.roster_version, 0);
    drop(http);

    let http = Recorded::load("cache.404").serve();
    let unknown = "c_00000000000000000000000000".parse().expect("a cache id");
    assert!(
        client
            .cache(&token, &unknown)
            .await
            .expect_err("unknown")
            .is_not_found()
    );
    drop(http);

    let http = Recorded::load("owner_keys.200").serve();
    let keys = client.owner_keys(&token, &ctx.cache).await.expect("owner keys");
    assert_eq!(keys.len(), 2);
    assert!(keys.iter().any(|key| key.to_hex() == "07".repeat(32)));
    drop(http);

    let http = Recorded::load("tenant_tokens.200").serve();
    let tokens = client.tokens(&token).await.expect("tokens");
    assert!(
        tokens
            .iter()
            .any(|listed| listed.name == "owner" && listed.revoked_at.is_none())
    );
    drop(http);

    let http = Recorded::load("tenant_users.200").serve();
    let users = client.users(&token).await.expect("users");
    let labels: Vec<&str> = users.iter().map(|user| user.label.as_str()).collect();
    assert_eq!(labels, ["alice"]);
    drop(http);

    let http = Recorded::load("tenant_grants.200").serve();
    assert!(!client.grants(&token).await.expect("grants").is_empty());
    drop(http);

    let http = Recorded::load("tenant_oidc_issuers.200").serve();
    let issuers = client.issuers(&token).await.expect("issuers");
    assert_eq!(issuers[0].issuer, ctx.issuer);
    assert_eq!(issuers[0].shape, "custom");
    assert_eq!(
        issuers[0].audiences,
        [ctx.client_id.clone(), format!("oxabl-cache:{}", ctx.tenant)]
    );
    drop(http);

    let _http = Recorded::load("tenant_oidc_policies.200").serve();
    let policies = client.workload_policies(&token).await.expect("workload policies");
    assert_eq!(policies[0].name, "ci");
    assert_eq!(policies[0].claims, ["sub"]);
}

#[laravel::test]
async fn the_owner_stores_and_reads_a_sealed_vault(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();

    let http = Recorded::load("vault.404").serve();
    assert!(
        client
            .vault(&token, &ctx.cache)
            .await
            .expect_err("no vault yet")
            .is_not_found()
    );
    drop(http);

    let sealed = b"age-encryption.org/v1\n-> scrypt recorded placeholder\n";
    let recorded = Recorded::load("vault_put.200");
    let http = recorded.serve();
    let written = client.put_vault(&token, &ctx.cache, 1, sealed).await.expect("stored");
    assert_eq!(written.version, 1);
    http.assert_sent(|request| {
        recorded.matches(request)
            && sent_by_member(request, &token)
            && request.data() == json!({"version": 1, "vault": "YWdlLWVuY3J5cHRpb24ub3JnL3YxCi0+IHNjcnlwdCByZWNvcmRlZCBwbGFjZWhvbGRlcgo="})
    });
    drop(http);

    let http = Recorded::load("vault_put.409").serve();
    let stale = client
        .put_vault(&token, &ctx.cache, 1, sealed)
        .await
        .expect_err("the same version again");
    assert!(stale.is_conflict("vault_version"), "{stale:?}");
    drop(http);

    let _http = Recorded::load("vault.200").serve();
    let vault = client.vault(&token, &ctx.cache).await.expect("vault");
    assert_eq!(vault.version, 1);
    assert_eq!(vault.sealed, sealed);
}

#[laravel::test]
async fn join_requests_reach_the_page_without_their_id_tokens(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();

    let http = Recorded::load("join_requests.200").serve();
    let batch = client.join_requests(&token, &ctx.cache).await.expect("join requests");
    assert_eq!(batch.requests.len(), 1);
    assert_eq!(batch.requests[0].id, ctx.join_request);
    assert_eq!(batch.requests[0].label, "bob");
    let page = serde_json::to_string(&batch.requests).expect("page props");
    assert!(
        !page.contains("id_token") && !page.contains("recorded.id-token.placeholder"),
        "{page}"
    );
    assert!(!format!("{batch:?}").contains("recorded.id-token.placeholder"));
    assert!(
        batch
            .forwarded
            .contains("\"id_token\":\"recorded.id-token.placeholder\""),
        "the worker gets them"
    );
    drop(http);

    let http = Recorded::load("join_requests.403").serve();
    assert!(
        client
            .join_requests(&token, &ctx.cache)
            .await
            .expect_err("a reader")
            .is_forbidden()
    );
    drop(http);

    let recorded = Recorded::load("join_decide.204");
    let http = recorded.serve();
    client
        .decide_join_request(&token, &ctx.cache, &ctx.join_request, JoinDecision::Approved)
        .await
        .expect("approved");
    http.assert_sent(|request| recorded.matches(request) && request.data() == json!({"state": "approved"}));
    drop(http);

    let _http = Recorded::load("join_decide.409").serve();
    let decided = client
        .decide_join_request(&token, &ctx.cache, &ctx.join_request, JoinDecision::Approved)
        .await
        .expect_err("already decided");
    assert_eq!(decided.status(), Some(409));
}

#[laravel::test]
async fn the_owner_publishes_a_roster_under_its_version(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();

    let http = Recorded::load("roster.404").serve();
    assert!(
        client
            .roster(&token, &ctx.cache)
            .await
            .expect_err("no roster yet")
            .is_not_found()
    );
    drop(http);

    let recorded = Recorded::load("roster.200");
    let http = recorded.serve();
    let roster = client.roster(&token, &ctx.cache).await.expect("roster");
    assert_eq!(roster.version, 1);
    assert_eq!(roster.bytes, recorded.body_bytes());
    assert!(roster.bytes.starts_with(b"OXRS"));
    http.assert_sent(|request| request.has_header("accept", "application/vnd.oxabl-cache.v1"));
    drop(http);

    let recorded = Recorded::load("roster_put.204");
    let http = recorded.serve();
    client
        .put_roster(&token, &ctx.cache, 0, &roster.bytes)
        .await
        .expect("published");
    http.assert_sent(|request| {
        recorded.matches(request)
            && sent_by_member(request, &token)
            && request.has_header("if-match", "\"v0\"")
            && request.has_header("content-type", "application/vnd.oxabl-cache.v1")
            && request.body() == roster.bytes.as_slice()
    });
    drop(http);

    let http = Recorded::load("roster_put.412").serve();
    let stale = client
        .put_roster(&token, &ctx.cache, 0, &roster.bytes)
        .await
        .expect_err("stale");
    assert!(stale.is_stale(), "{stale:?}");
    drop(http);

    let _http = Recorded::load("roster_put.400").serve();
    let Error::Refused(refusal) = client
        .put_roster(&token, &ctx.cache, 1, b"OXRS")
        .await
        .expect_err("unsigned")
    else {
        panic!("a refusal");
    };
    assert_eq!(refusal.code.as_deref(), Some("bad_request"));
}

#[laravel::test]
async fn sign_in_settings_read_and_change_the_issuer(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();

    let http = Recorded::load("sign_in.200").serve();
    let sign_in = client.sign_in(&token).await.expect("sign-in");
    assert_eq!(sign_in.issuer, ctx.issuer);
    assert_eq!(sign_in.client_id, ctx.client_id);
    drop(http);

    let http = Recorded::load("sign_in.404").serve();
    assert!(client.sign_in(&token).await.expect_err("not set up").is_not_found());
    drop(http);

    let pair = NewSignIn {
        issuer: ctx.issuer.clone(),
        client_id: ctx.client_id.clone(),
        id_token: "proof.of-the.pair".into(),
    };
    let recorded = Recorded::load("sign_in_set.204");
    let http = recorded.serve();
    client.set_sign_in(&token, &pair).await.expect("set");
    http.assert_sent(|request| {
        recorded.matches(request)
            && sent_by_member(request, &token)
            && request.data()
                == json!({"issuer": ctx.issuer, "client_id": ctx.client_id, "id_token": "proof.of-the.pair"})
    });
    drop(http);
    assert!(
        !format!("{pair:?}").contains("proof.of-the.pair"),
        "the proof never prints"
    );

    let http = Recorded::load("sign_in_set.400").serve();
    let unregistered = NewSignIn {
        issuer: "https://idp.test/unregistered".into(),
        ..pair.clone()
    };
    let refused = client
        .set_sign_in(&token, &unregistered)
        .await
        .expect_err("unregistered");
    assert_eq!(refused.status(), Some(400));
    drop(http);

    let http = Recorded::load("sign_in_set.403").serve();
    let refused = client
        .set_sign_in(&token, &pair)
        .await
        .expect_err("a proof of another key");
    assert!(refused.is_forbidden(), "{refused:?}");
    drop(http);

    let http = Recorded::load("sign_in_set.409").serve();
    let held = client
        .set_sign_in(&token, &pair)
        .await
        .expect_err("a pair another tenant holds");
    assert!(held.is_conflict("audience_held"), "{held:?}");
    drop(http);

    let recorded = Recorded::load("sign_in_clear.204");
    let http = recorded.serve();
    client.clear_sign_in(&token).await.expect("cleared");
    http.assert_sent(|request| recorded.matches(request) && sent_by_member(request, &token));
}

#[laravel::test]
async fn sign_in_settings_list_create_and_delete_access_policies(_app: Application) {
    let ctx = context();
    let client = cache_client();
    let token = member();
    let policy = NewAccessPolicy {
        name: "readers".into(),
        issuer: ctx.issuer.clone(),
        claim: "groups".into(),
        value: "/oxabl-readers".into(),
        grants: vec![PolicyGrant {
            cache: ctx.cache.clone(),
            scopes: vec!["read".into()],
        }],
    };

    let http = Recorded::load("access_policies.200").serve();
    let policies = client.access_policies(&token).await.expect("policies");
    assert_eq!(policies[0].name, "readers");
    assert_eq!(policies[0].claim, "groups");
    drop(http);

    let recorded = Recorded::load("access_policy_create.201");
    let http = recorded.serve();
    let saved = client.create_access_policy(&token, &policy).await.expect("created");
    assert!(saved.created);
    assert_eq!(saved.name, "readers");
    http.assert_sent(|request| {
        recorded.matches(request)
            && request.data()
                == json!({
                    "name": "readers", "issuer": ctx.issuer, "claim": "groups", "value": "/oxabl-readers",
                    "grants": [{"cache": ctx.cache.as_str(), "scopes": ["read"]}],
                })
    });
    drop(http);

    let http = Recorded::load("access_policy_create.200").serve();
    assert!(
        !client
            .create_access_policy(&token, &policy)
            .await
            .expect("the same again")
            .created
    );
    drop(http);

    let http = Recorded::load("access_policy_create.409").serve();
    let clash = client
        .create_access_policy(&token, &policy)
        .await
        .expect_err("another policy, same name");
    assert!(clash.is_conflict("exists"), "{clash:?}");
    drop(http);

    let recorded = Recorded::load("access_policy_delete.204");
    let http = recorded.serve();
    client.delete_access_policy(&token, "readers").await.expect("deleted");
    http.assert_sent(|request| recorded.matches(request) && request.data() == json!({"name": "readers"}));
}

#[laravel::test]
async fn a_refusal_carries_the_servers_error_envelope(_app: Application) {
    let recorded = Recorded::load("vault_put.409");
    let envelope = recorded.body.clone().expect("an envelope");
    let http = recorded.serve();

    let error = cache_client()
        .put_vault(&member(), &context().cache, 1, b"age-encryption.org/v1\n")
        .await
        .expect_err("a conflict");

    let Error::Refused(refusal) = error else {
        panic!("a refusal: {error:?}");
    };
    assert_eq!(refusal.status, 409);
    assert_eq!(refusal.code.as_deref(), Some("conflict"));
    assert_eq!(refusal.reason.as_deref(), Some("vault_version"));
    assert_eq!(refusal.message, envelope["error"]["message"].as_str().expect("message"));
    assert_eq!(refusal.request_id.as_deref(), envelope["error"]["request_id"].as_str());
    assert!(!refusal.retryable);
    drop(http);
}

#[laravel::test]
async fn an_error_page_that_is_not_the_envelope_is_still_a_refusal(_app: Application) {
    let _http = client::fake()
        .with(
            &format!("{SERVER}/*"),
            client::response().status(502).body("<html>bad gateway</html>"),
        )
        .prevent_stray_requests();

    let error = cache_client().me(&member()).await.expect_err("a proxy error");

    let Error::Refused(refusal) = error else {
        panic!("a refusal: {error:?}");
    };
    assert_eq!(refusal.status, 502);
    assert_eq!(refusal.code, None);
    assert_eq!(refusal.message, "Bad Gateway");
    assert!(refusal.retryable);
}

#[laravel::test]
async fn decoders_refuse_an_answer_that_breaks_the_contract(_app: Application) {
    let client = cache_client();
    let token = member();
    let broken = [
        Recorded::load("me.200").with_body(|body| drop(body.as_object_mut().expect("object").remove("tenant_admin"))),
        Recorded::load("me.200").with_body(|body| body["tenant"] = json!("acme")),
        Recorded::load("me.200").with_body(|body| body["caches"][0]["quota"]["live_bytes"] = json!(-1)),
        Recorded::load("me.200").with_body(|body| body["caches"][0]["epoch"] = json!(1.5)),
        Recorded::load("me.200").with_body(|body| body["caches"][0]["id"] = json!(null)),
    ];

    for recorded in broken {
        let _http = recorded.serve();
        let error = client.me(&token).await.expect_err("a broken answer");
        assert!(
            matches!(error, Error::Malformed(_)),
            "{error:?} for {:?}",
            recorded.body
        );
    }
}

#[laravel::test]
async fn a_null_member_must_still_be_present(_app: Application) {
    let client = cache_client();
    let token = member();
    let without = Recorded::load("tenant_tokens.200")
        .with_body(|body| drop(body["tokens"][0].as_object_mut().expect("object").remove("revoked_at")));
    let _http = without.serve();

    let error = client.tokens(&token).await.expect_err("revoked_at is missing");

    assert!(
        matches!(&error, Error::Malformed(detail) if detail.contains("revoked_at")),
        "{error:?}"
    );
}

#[laravel::test]
async fn login_config_origins_may_be_null_but_must_be_present(_app: Application) {
    let client = cache_client();
    let tenant = context().tenant;

    let null = Recorded::load("login_config.200").with_body(|body| body["token_endpoint_origin"] = json!(null));
    let http = null.serve();
    let config = client.login_config(Some(&tenant)).await.expect("a null origin");
    assert_eq!(config.token_endpoint_origin, None);
    assert_eq!(config.jwks_uri_origin.as_deref(), Some("https://idp.test"));
    drop(http);

    let missing = Recorded::load("login_config.200")
        .with_body(|body| drop(body.as_object_mut().expect("object").remove("jwks_uri_origin")));
    let _http = missing.serve();
    let error = client.login_config(Some(&tenant)).await.expect_err("a missing origin");
    assert!(
        matches!(&error, Error::Malformed(detail) if detail.contains("jwks_uri_origin")),
        "{error:?}"
    );
}

#[laravel::test]
async fn decoders_accept_members_the_server_adds_later(_app: Application) {
    let recorded = Recorded::load("me.200").with_body(|body| {
        body["plan"] = json!("team");
        body["caches"][0]["webhooks"] = json!(2);
    });
    let _http = recorded.serve();

    let me = cache_client().me(&member()).await.expect("an answer with new members");

    assert_eq!(me.caches.len(), 1);
}

#[laravel::test]
async fn a_list_over_the_grant_bound_is_refused(_app: Application) {
    let recorded = Recorded::load("exchange.200").with_body(|body| {
        body["grants"] = json!(vec![json!({"cache": null, "scopes": ["read"]}); 1_001]);
    });
    let _http = recorded.serve();

    let error = cache_client()
        .exchange(None, "header.claims.signature")
        .await
        .expect_err("too many grants");

    assert!(matches!(error, Error::Malformed(_)), "{error:?}");
}

#[laravel::test]
async fn an_answer_over_the_body_limit_is_refused(_app: Application) {
    let limits = Limits {
        response_bytes: 1024,
        ..Limits::default()
    };
    let client = app::cache::CacheClient::new(&server(), limits);
    let big = Recorded::load("me.200").with_body(|body| body["principal"] = json!("p".repeat(2048)));
    let _http = big.serve();

    let error = client.me(&member()).await.expect_err("too large");

    assert_eq!(error, Error::TooLarge(1024));
}

#[laravel::test]
async fn a_roster_over_one_mebibyte_is_refused(_app: Application) {
    let _http = client::fake()
        .with(
            &format!("{SERVER}/*"),
            client::response()
                .header("etag", "\"v1\"")
                .header("content-type", "application/vnd.oxabl-cache.v1")
                .body(vec![b'x'; 1024 * 1024 + 1]),
        )
        .prevent_stray_requests();

    let error = cache_client()
        .roster(&member(), &context().cache)
        .await
        .expect_err("too large");

    assert_eq!(error, Error::TooLarge(1024 * 1024));
}

#[laravel::test]
async fn a_server_that_does_not_answer_times_out(_app: Application) {
    // The kernel accepts the connection into the backlog; nothing ever reads the request...
    let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port");
    let address = format!("http://{}", silent.local_addr().expect("address"));
    let limits = Limits {
        timeout: Duration::from_millis(300),
        ..Limits::default()
    };
    let client = app::cache::CacheClient::new(&address.parse().expect("a server address"), limits);

    let started = Instant::now();
    let error = client.me(&member()).await.expect_err("no answer");

    assert_eq!(error, Error::Timeout);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[laravel::test]
async fn an_unreachable_server_is_a_transport_error(_app: Application) {
    let _http = client::fake()
        .with(&format!("{SERVER}/*"), client::failed_connection())
        .prevent_stray_requests();

    let error = cache_client().me(&member()).await.expect_err("no connection");

    assert_eq!(error, Error::Unreachable);
}

#[laravel::test]
async fn a_session_token_never_prints(_app: Application) {
    let token = SessionToken::new("oxs_secret_value");

    assert_eq!(format!("{token:?}"), "[redacted]");
}

#[laravel::test]
async fn the_operator_client_creates_a_tenant_with_its_token_and_never_prints_it(_app: Application) {
    let ctx = context();
    let secret = "oxo_01jx5c3jtx4p3p5bbc9b91pfre_operatorsecretoftheclienttest";
    let admin = AdminClient::new(&server(), secret.parse().expect("a token"), Limits::default());
    let request = NewTenant {
        name: ctx.organization.clone(),
        limits: None,
        admin: AdminProof {
            issuer: ctx.issuer.clone(),
            client_id: ctx.wizard_client_id.clone(),
            id_token: "header.claims.signature-of-the-client-test".into(),
            required_claim: None,
            clients: NamedClients::default(),
        },
    };

    let recorded = Recorded::load("tenant_create.201");
    let http = recorded.serve();
    let created = admin.create_tenant(&request).await.expect("a tenant");
    assert_eq!(
        (created.name.as_str(), created.status.as_str()),
        (ctx.organization.as_str(), "active")
    );
    http.assert_sent(|request| {
        recorded.matches(request)
            && request.has_header("authorization", &format!("Bearer {secret}"))
            && request.has_header("user-agent", USER_AGENT)
    });
    drop(http);

    let held = Recorded::load("tenant_create.409").serve();
    let refused = admin.create_tenant(&request).await.expect_err("a held pair");
    assert!(refused.is_conflict("audience_held"), "{refused:?}");
    drop(held);
    let shared = Recorded::load("tenant_create.400").serve();
    let refused = admin.create_tenant(&request).await.expect_err("a shared issuer");
    assert!(refused.is_bad_request("required_claim_needed"), "{refused:?}");
    drop(shared);

    let listed = Recorded::load("tenants_list.200");
    let http = listed.serve();
    let found = admin
        .tenant_named(&ctx.organization)
        .await
        .expect("the list")
        .expect("the organization's tenant");
    assert_eq!(
        (found.name.as_str(), found.status.as_str()),
        (ctx.organization.as_str(), "active")
    );
    http.assert_sent(|request| {
        listed.matches(request) && request.has_header("authorization", &format!("Bearer {secret}"))
    });
    assert_eq!(admin.tenant_named("o_unknown").await.expect("the list"), None);
    drop(http);
    let unread = Recorded::load("tenants_list.403").serve();
    let refused = admin.tenant_named(&ctx.organization).await.expect_err("no read scope");
    assert!(refused.is_forbidden(), "{refused:?}");
    drop(unread);

    for printed in [format!("{admin:?}"), format!("{request:?}")] {
        assert!(!printed.contains("operatorsecretoftheclienttest"), "{printed}");
        assert!(!printed.contains("signature-of-the-client-test"), "{printed}");
    }
}

#[laravel::test]
async fn login_config_resolves_each_flows_client_and_never_holds_its_secret(_app: Application) {
    let recorded = Recorded::load("login_config_flows.200");
    let body = recorded.body.clone().expect("a body");
    let secret = body["clients"]["device"]["client_secret"].as_str().expect("a secret");
    let tenant: TenantId = body["tenant"].as_str().expect("a tenant").parse().expect("a tenant id");
    let _http = recorded.serve();

    let config = cache_client().login_config(Some(&tenant)).await.expect("login-config");

    assert_eq!(config.device_client_id(), body["clients"]["device"]["client_id"]);
    assert_eq!(config.loopback_client_id(), body["clients"]["loopback"]["client_id"]);
    let clients = config.clients.as_ref().expect("the flows");
    assert_eq!(
        (clients.device.state, clients.loopback.state),
        (FlowState::Pending, FlowState::Pending)
    );
    assert!(secret.len() >= 20);
    let held = format!("{config:?} {}", serde_json::to_string(&config).expect("JSON"));
    assert!(
        !held.contains(secret),
        "the decoded login-config holds the secret: {held}"
    );
}

#[laravel::test]
async fn a_server_without_flow_clients_resolves_every_flow_to_the_client_id(_app: Application) {
    let older = Recorded::load("login_config.200").with_body(|body| {
        body.as_object_mut().expect("object").remove("clients");
    });
    let _http = older.serve();

    let config = cache_client()
        .login_config(Some(&context().tenant))
        .await
        .expect("login-config");

    assert_eq!(config.clients, None);
    assert_eq!(
        (config.device_client_id(), config.loopback_client_id()),
        (config.client_id.as_str(), config.client_id.as_str())
    );
}

#[laravel::test]
async fn a_flow_client_id_is_named_pending_or_taken_at_once_and_cleared(_app: Application) {
    let client = cache_client();
    let secret = "fake-client-secret-of-the-client-tests";
    let named = NewFlowClient {
        client_id: "native-client-id".to_owned(),
        secret: SecretChange::Set(ClientSecret::new(secret)),
    };
    assert!(!format!("{named:?}").contains(secret), "Debug hides the secret");

    let pending = Recorded::load("sign_in_client_set.202");
    let until = pending.body.as_ref().expect("a body")["pending_until"]
        .as_u64()
        .expect("a time");
    let http = pending.serve();
    let set = client
        .set_flow_client(&member(), Flow::Device, &named)
        .await
        .expect("pending");
    assert_eq!(set, FlowSet::Pending { pending_until: until });
    http.assert_sent(|request| {
        pending.matches(request)
            && request.has_header("authorization", "Bearer oxs_member_session_of_the_test")
            && request.data() == json!({"client_id": "native-client-id", "client_secret": secret})
    });
    drop(http);

    let _http = Recorded::load("sign_in_client_set.204").serve();
    let set = client
        .set_flow_client(&member(), Flow::Device, &named)
        .await
        .expect("done");
    assert_eq!(set, FlowSet::Done);
    drop(_http);

    let held = Recorded::load("sign_in_client_set.409");
    let _http = held.serve();
    let refused = NewFlowClient {
        client_id: "held".to_owned(),
        secret: SecretChange::Keep,
    };
    let error = client
        .set_flow_client(&member(), Flow::Loopback, &refused)
        .await
        .expect_err("held");
    assert!(error.is_conflict("audience_held"), "{error:?}");
    drop(_http);

    let cleared = Recorded::load("sign_in_client_clear.204");
    let http = cleared.serve();
    client
        .clear_flow_client(&member(), Flow::Loopback)
        .await
        .expect("cleared");
    http.assert_sent(|request| cleared.matches(request));
}
