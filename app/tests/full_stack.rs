//! The app's typed client against a real `oxabl-cache-server`, with no browser: every call the
//! app makes in milestone 1, made over HTTP with real ID tokens from the fake identity provider.
//!
//! The test needs a server, a provider and a tenant, which `tests/e2e/tests/app_fixtures.rs`
//! starts; `scripts/full-stack.sh` builds both and runs them. It is ignored in a plain
//! `cargo test`. The browser suite (`tests/browser/`) covers the pages against the same server;
//! this test covers the client's calls and its decoders with real values.

use app::cache::{
    AdminClient, AdminProof, CacheClient, CacheId, ClientSecret, CreatedTenant, Error, Flow, FlowSet, FlowState,
    JoinDecision, Limits, LoginClient, NamedClient, NamedClients, NewAccessPolicy, NewFlowClient, NewSignIn, NewTenant,
    OwnerKey, PolicyGrant, SecretChange, SessionToken, TenantId, TenantLimits,
};
use app::config::billing::PlanLimits;
use app::config::mode::{OperatorToken, ServerUrl};
use app::hosted::{teardown, usage};
use app::models::{CacheEvent, Membership, Notice, Organization, Role, User};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laravel::db::{self, col};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde::Deserialize;

/// The flows' own client ids the wizard's tenant is made with, and the device client's secret.
const FULL_STACK_DEVICE_CLIENT_ID: &str = "full-stack-device-client";
const FULL_STACK_LOOPBACK_CLIENT_ID: &str = "full-stack-loopback-client";
const FULL_STACK_CLIENT_SECRET: &str = "fake-device-client-secret-of-the-full-stack";

/// What `tests/e2e/tests/app_fixtures.rs` prepared: the server and its tenant, tokens and proofs.
#[derive(Deserialize)]
struct Context {
    server: String,
    tenant: TenantId,
    cache: CacheId,
    issuer: String,
    client_id: String,
    /// A fresh ID token of the tenant's issuer for alice, who holds `read` through an access policy.
    alice_id_token: String,
    tenant_admin_token: String,
    cache_admin_token: String,
    /// Fresh ID tokens of the issuer for the client id, each good for one sign-in change.
    sign_in_proofs: Vec<String>,
    owner_key: String,
    first_roster_base64: String,
    /// The request bob filed, which the owner decides.
    join_request: String,
    join_label: String,
    /// The hosted app's operator token, with the scopes the hosted service needs.
    app_operator_token: String,
    /// An organization's public id, the name of the tenant the wizard creates.
    organization: String,
    wizard_client_id: String,
    /// A fresh ID token of the issuer for the wizard's client id.
    wizard_proof: String,
    /// The server's `[notify]` secret, which the hosted app holds as `CACHE_EVENTS_SECRET`.
    notify_secret: String,
    /// The request of the server's event sink that carried the join request bob filed.
    event_delivery: Delivery,
    /// What bob filed with the join request, which no notice may carry.
    join_descriptor: String,
    join_id_token: String,
}

/// One request of the event sink, as the server sent it.
#[derive(Deserialize)]
struct Delivery {
    timestamp: String,
    signature: String,
    body: String,
}

/// The hosted app, holding the server's `[notify]` secret, with the database queue as a deployment
/// has it, so a queued job waits for a worker.
fn hosted_with_the_servers_secret() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", context().notify_secret)
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("MAIL_MAILER", "log")
        .with_env("LOG_CHANNEL", "stderr")
        .with_env("LOG_LEVEL", "debug")
        .create()
}

fn context() -> Context {
    let path = std::env::var("OXABL_FULL_STACK_CONTEXT")
        .expect("OXABL_FULL_STACK_CONTEXT is not set: run app/scripts/full-stack.sh");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));

    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

#[laravel::test]
#[ignore = "needs a real server: run app/scripts/full-stack.sh"]
async fn the_apps_calls_work_against_a_real_server(_app: Application) {
    let ctx = context();
    let server: ServerUrl = ctx.server.parse().expect("the server's address");
    let client = CacheClient::new(&server, Limits::default());
    let admin = SessionToken::new(ctx.tenant_admin_token.clone());
    let owner = SessionToken::new(ctx.cache_admin_token.clone());

    // Sign-in: what the page reads, and a real ID token for a session.
    let config = client.login_config(Some(&ctx.tenant)).await.expect("login config");
    assert_eq!(config.tenant, ctx.tenant);
    assert_eq!(config.issuer, ctx.issuer);
    assert_eq!(config.client_id, ctx.client_id);
    assert!(
        config.scopes.iter().any(|scope| scope == "openid"),
        "{:?}",
        config.scopes
    );
    assert_eq!(config.token_endpoint_origin.as_deref(), Some("https://idp.test"));

    let session = client
        .exchange(Some(&ctx.tenant), &ctx.alice_id_token)
        .await
        .expect("a session");
    assert!(session.expires_at > 0);
    assert!(
        session
            .grants
            .iter()
            .any(|grant| grant.cache.as_ref() == Some(&ctx.cache) && grant.scopes == ["read"]),
        "{:?}",
        session.grants
    );
    let alice = session.token;

    // The caches page: the member's view, and the tenant administrator's.
    let me = client.me(&alice).await.expect("me");
    assert_eq!(me.tenant, ctx.tenant);
    assert!(!me.tenant_admin);
    assert_eq!(
        me.caches.iter().map(|cache| &cache.id).collect::<Vec<_>>(),
        [&ctx.cache]
    );
    let refused = client
        .tenant_caches(&alice)
        .await
        .expect_err("a member is no tenant administrator");
    assert!(refused.is_forbidden(), "{refused:?}");
    let caches = client.tenant_caches(&admin).await.expect("the tenant's caches");
    assert_eq!(caches.iter().map(|cache| &cache.id).collect::<Vec<_>>(), [&ctx.cache]);

    // The cache page: the cache, then the tenant's lists.
    let info = client.cache(&owner, &ctx.cache).await.expect("the cache");
    assert_eq!(info.id, ctx.cache);
    let unknown: CacheId = "c_00000000000000000000000000".parse().expect("a cache id");
    assert!(
        client
            .cache(&owner, &unknown)
            .await
            .expect_err("unknown")
            .is_not_found()
    );
    assert!(
        client
            .tokens(&admin)
            .await
            .expect("tokens")
            .iter()
            .any(|token| token.name == "owner" && token.revoked_at.is_none())
    );
    let users = client.users(&admin).await.expect("users");
    assert!(users.iter().any(|user| user.label == "alice"), "{users:?}");
    assert!(!client.grants(&admin).await.expect("grants").is_empty());
    let issuers = client.issuers(&admin).await.expect("issuers");
    assert_eq!(issuers[0].issuer, ctx.issuer);
    let workloads = client.workload_policies(&admin).await.expect("workload policies");
    assert_eq!(workloads[0].name, "ci");

    // Owner keys, and the access policies the settings page changes.
    let owner_key: OwnerKey = ctx.owner_key.parse().expect("an owner key");
    let other_key: OwnerKey = "07".repeat(32).parse().expect("an owner key");
    client
        .put_owner_keys(&admin, &ctx.cache, &[owner_key, other_key])
        .await
        .expect("owner keys stored");
    let keys: Vec<String> = client
        .owner_keys(&admin, &ctx.cache)
        .await
        .expect("owner keys")
        .iter()
        .map(OwnerKey::to_hex)
        .collect();
    assert!(
        keys.contains(&ctx.owner_key) && keys.contains(&"07".repeat(32)),
        "{keys:?}"
    );

    let policy = NewAccessPolicy {
        name: "contract".into(),
        issuer: ctx.issuer.clone(),
        claim: "groups".into(),
        value: "/contract".into(),
        grants: vec![PolicyGrant {
            cache: ctx.cache.clone(),
            scopes: vec!["read".into()],
        }],
    };
    assert!(
        client
            .create_access_policy(&admin, &policy)
            .await
            .expect("created")
            .created
    );
    assert!(
        !client
            .create_access_policy(&admin, &policy)
            .await
            .expect("the same policy again")
            .created
    );
    let policies = client.access_policies(&admin).await.expect("access policies");
    assert!(policies.iter().any(|listed| listed.name == "contract"), "{policies:?}");
    let other = NewAccessPolicy {
        value: "/someone-else".into(),
        ..policy
    };
    let conflict = client
        .create_access_policy(&admin, &other)
        .await
        .expect_err("the name with another value");
    assert_eq!(conflict.status(), Some(409), "{conflict:?}");
    client.delete_access_policy(&admin, "contract").await.expect("deleted");

    // The owner's vault, the join request and the roster.
    assert!(
        client
            .vault(&owner, &ctx.cache)
            .await
            .expect_err("no vault")
            .is_not_found()
    );
    let sealed = b"age-encryption.org/v1\n-> scrypt full stack placeholder\n";
    let written = client
        .put_vault(&owner, &ctx.cache, 1, sealed)
        .await
        .expect("vault stored");
    assert_eq!(written.version, 1);
    let stale = client
        .put_vault(&owner, &ctx.cache, 1, sealed)
        .await
        .expect_err("the same version again");
    assert!(stale.is_conflict("vault_version"), "{stale:?}");
    let vault = client.vault(&owner, &ctx.cache).await.expect("vault");
    assert_eq!((vault.version, vault.sealed.as_slice()), (1, sealed.as_slice()));

    let forbidden = client
        .join_requests(&alice, &ctx.cache)
        .await
        .expect_err("a reader lists no join requests");
    assert!(forbidden.is_forbidden(), "{forbidden:?}");
    let batch = client.join_requests(&owner, &ctx.cache).await.expect("join requests");
    assert_eq!(batch.requests.len(), 1);
    assert_eq!(batch.requests[0].id.as_str(), ctx.join_request);
    assert_eq!(batch.requests[0].label, ctx.join_label);
    assert!(
        batch.forwarded.contains("\"id_token\""),
        "the worker's copy keeps the token"
    );
    let request = batch.requests[0].id.clone();
    client
        .decide_join_request(&owner, &ctx.cache, &request, JoinDecision::Approved)
        .await
        .expect("approved");
    let decided = client
        .decide_join_request(&owner, &ctx.cache, &request, JoinDecision::Approved)
        .await
        .expect_err("already decided");
    assert_eq!(decided.status(), Some(409), "{decided:?}");

    let roster = STANDARD.decode(&ctx.first_roster_base64).expect("roster bytes");
    assert!(
        client
            .roster(&owner, &ctx.cache)
            .await
            .expect_err("no roster")
            .is_not_found()
    );
    client
        .put_roster(&owner, &ctx.cache, 0, &roster)
        .await
        .expect("roster published");
    let stale = client
        .put_roster(&owner, &ctx.cache, 0, &roster)
        .await
        .expect_err("the old version again");
    assert!(stale.is_stale(), "{stale:?}");
    let published = client.roster(&owner, &ctx.cache).await.expect("roster");
    assert_eq!((published.version, published.bytes), (1, roster));

    // The caches page creates a cache with a placeholder key and gives the admin the owner's
    // scopes on it, which the next session holds.
    let placeholder: OwnerKey = "07".repeat(32).parse().expect("an owner key");
    let second = client
        .create_cache(&admin, "full stack second", &placeholder)
        .await
        .expect("a new cache");
    assert_ne!(second, ctx.cache);
    let other: OwnerKey = "08".repeat(32).parse().expect("an owner key");
    let taken = client
        .create_cache(&admin, "full stack second", &other)
        .await
        .expect_err("the name again, with another key");
    assert!(taken.is_conflict("exists"), "{taken:?}");
    let by_member = client
        .create_cache(&alice, "by a member", &placeholder)
        .await
        .expect_err("a member creates no cache");
    assert!(by_member.is_forbidden(), "{by_member:?}");
    let principal = client.me(&alice).await.expect("me").principal;
    client
        .put_grant(&admin, &principal, &second, &["read", "write:personal", "cache:admin"])
        .await
        .expect("the owner's scopes granted");
    assert!(
        !client
            .me(&alice)
            .await
            .expect("me")
            .caches
            .iter()
            .any(|cache| cache.id == second),
        "a session keeps the grants it was opened with"
    );
    let next = client
        .exchange(Some(&ctx.tenant), &ctx.alice_id_token)
        .await
        .expect("the next session");
    let held = client.me(&next.token).await.expect("me");
    assert!(
        held.caches
            .iter()
            .any(|cache| cache.id == second && cache.scopes.iter().any(|scope| scope == "cache:admin")),
        "{:?}",
        held.caches
    );
    client.sign_out(&next.token).await.expect("signed out");

    // Sign-in settings: read, change with a proof, refuse an unregistered issuer, clear.
    let pair = client.sign_in(&admin).await.expect("sign-in");
    assert_eq!(
        (pair.issuer.as_str(), pair.client_id.as_str()),
        (ctx.issuer.as_str(), ctx.client_id.as_str())
    );
    let again = NewSignIn {
        issuer: ctx.issuer.clone(),
        client_id: ctx.client_id.clone(),
        id_token: ctx.sign_in_proofs[0].clone(),
    };
    client.set_sign_in(&admin, &again).await.expect("sign-in set");
    let unregistered = NewSignIn {
        issuer: "https://idp.test/unregistered".into(),
        id_token: ctx.sign_in_proofs[1].clone(),
        ..again
    };
    let refused = client
        .set_sign_in(&admin, &unregistered)
        .await
        .expect_err("an issuer the tenant did not register");
    assert_eq!(refused.status(), Some(400), "{refused:?}");
    client.clear_sign_in(&admin).await.expect("sign-in cleared");
    assert!(client.sign_in(&admin).await.expect_err("cleared").is_not_found());

    // Sign out: the session stops working.
    client.sign_out(&alice).await.expect("signed out");
    assert_eq!(
        client.me(&alice).await.expect_err("a revoked session"),
        Error::Unauthenticated
    );

    let created = provisioning_creates_a_tenant_whose_proof_also_signs_in(&ctx, &server, &client).await;
    usage_is_read_and_a_suspended_tenant_is_held(&ctx, &server, &created).await;
    the_console_reads_the_tenants_and_the_health_and_sets_limits(&ctx, &server, &created).await;
}

/// The hosted wizard's last step: the tenant is created with the proof on the public listener,
/// the identical request again answers the same tenant, and the same ID token starts the owner's
/// first cache session, as a tenant admin.
async fn provisioning_creates_a_tenant_whose_proof_also_signs_in(
    ctx: &Context,
    server: &ServerUrl,
    client: &CacheClient,
) -> CreatedTenant {
    let operator: OperatorToken = ctx.app_operator_token.parse().expect("a token");
    let admin = AdminClient::new(server, operator, Limits::default());
    // The organization's plan's limits, as billing gives them.
    let plan = PlanLimits {
        hard_bytes: 5 * 1024 * 1024 * 1024,
        egress_bytes: 50 * 1024 * 1024 * 1024,
        rate: 30,
        burst: 60,
    };
    let request = NewTenant {
        name: ctx.organization.clone(),
        limits: Some(plan),
        admin: AdminProof {
            issuer: ctx.issuer.clone(),
            client_id: ctx.wizard_client_id.clone(),
            id_token: ctx.wizard_proof.clone(),
            required_claim: None,
            clients: NamedClients {
                device: Some(NamedClient {
                    client_id: FULL_STACK_DEVICE_CLIENT_ID.to_owned(),
                    client_secret: Some(ClientSecret::new(FULL_STACK_CLIENT_SECRET)),
                }),
                loopback: Some(NamedClient {
                    client_id: FULL_STACK_LOOPBACK_CLIENT_ID.to_owned(),
                    client_secret: None,
                }),
            },
        },
    };

    let created = admin.create_tenant(&request).await.expect("a new tenant");
    assert_eq!(
        (created.name.as_str(), created.status.as_str()),
        (ctx.organization.as_str(), "active")
    );
    assert_eq!(
        (created.hard_bytes, created.egress_bytes, created.rate, created.burst),
        (Some(plan.hard_bytes), Some(plan.egress_bytes), plan.rate, plan.burst),
        "the tenant is made with the plan's limits"
    );
    let again = admin.create_tenant(&request).await.expect("the identical request");
    assert_eq!(again, created, "the retry answers the same tenant");
    let found = admin.tenant_named(&ctx.organization).await.expect("the list");
    assert_eq!(
        found.as_ref(),
        Some(&created),
        "the list names the tenant the organization's name made"
    );
    assert_eq!(admin.tenant_named("o_nobodys").await.expect("the list"), None);

    let session = client
        .exchange(Some(&created.id), &ctx.wizard_proof)
        .await
        .expect("the proof also starts a cache session");
    let me = client.me(&session.token).await.expect("me");
    assert_eq!(me.tenant, created.id);
    assert!(me.tenant_admin, "the owner is the new tenant's administrator");
    let config = client.login_config(Some(&created.id)).await.expect("login config");
    assert_eq!(
        (config.issuer.as_str(), config.client_id.as_str()),
        (ctx.issuer.as_str(), ctx.wizard_client_id.as_str())
    );
    let clients = config.clients.as_ref().expect("the flows' clients");
    assert_eq!(
        (&clients.device, &clients.loopback),
        (
            &LoginClient {
                client_id: FULL_STACK_DEVICE_CLIENT_ID.to_owned(),
                state: FlowState::Pending
            },
            &LoginClient {
                client_id: FULL_STACK_LOOPBACK_CLIENT_ID.to_owned(),
                state: FlowState::Pending
            },
        ),
        "admin.clients names both flows' ids, pending for the first administrator"
    );
    flow_clients_are_named_and_cleared(client, &session.token).await;

    created
}

/// The sign-in settings' flow client calls against the server, with the new administrator's
/// session: a new id waits (202), the same id with only a new secret is taken at once, and a
/// cleared flow falls back to the sign-in's client id. The server never returns a secret.
async fn flow_clients_are_named_and_cleared(client: &CacheClient, session: &SessionToken) {
    let renamed = NewFlowClient {
        client_id: "full-stack-loopback-client-2".to_owned(),
        secret: SecretChange::Keep,
    };
    let set = client
        .set_flow_client(session, Flow::Loopback, &renamed)
        .await
        .expect("a new loopback id");
    assert!(matches!(set, FlowSet::Pending { .. }), "{set:?}");
    let rotated = NewFlowClient {
        client_id: FULL_STACK_DEVICE_CLIENT_ID.to_owned(),
        secret: SecretChange::Set(ClientSecret::new("fake-rotated-client-secret-of-the-full-stack")),
    };
    let set = client
        .set_flow_client(session, Flow::Device, &rotated)
        .await
        .expect("a new secret for the same id");
    assert_eq!(set, FlowSet::Done);
    let sign_in = client.sign_in(session).await.expect("the sign-in");
    let clients = sign_in.clients.expect("the flows' clients");
    assert_eq!(
        (clients.device.secret_set, clients.loopback.client_id.as_str()),
        (true, "full-stack-loopback-client-2")
    );
    client
        .clear_flow_client(session, Flow::Loopback)
        .await
        .expect("cleared");
    let sign_in = client.sign_in(session).await.expect("the sign-in");
    let loopback = sign_in.clients.expect("the flows' clients").loopback;
    assert_eq!(
        (loopback.client_id.as_str(), loopback.state),
        (sign_in.client_id.as_str(), FlowState::Active),
        "a cleared flow uses the sign-in's client id"
    );
}

/// The hosted service's daily usage read, and deleting an organization: its tenant is suspended,
/// and the app's scoped token may not delete it before 30 days of suspension by the server's clock.
/// Then billing's calls: a resume and new limits.
async fn usage_is_read_and_a_suspended_tenant_is_held(ctx: &Context, server: &ServerUrl, created: &CreatedTenant) {
    let operator: OperatorToken = ctx.app_operator_token.parse().expect("a token");
    let admin = AdminClient::new(server, operator, Limits::default());

    let month = usage::month_of(usage::today());
    let rows = admin.usage(&month).await.expect("the month's usage");
    let requests: u64 = rows
        .iter()
        .filter(|row| row.tenant == ctx.tenant && row.metric == "requests")
        .map(|row| row.value)
        .sum();
    assert!(requests >= 1, "the tenant's requests are counted: {rows:?}");

    assert_eq!(created.suspended_at, None, "an active tenant has no suspension time");
    let suspended = admin.suspend_tenant(&created.id).await.expect("suspended");
    let suspended_at = suspended.suspended_at.expect("the server stamps the suspension");
    assert_eq!(suspended.status, "suspended");
    let again = admin.suspend_tenant(&created.id).await.expect("suspended again");
    assert_eq!(
        again.suspended_at,
        Some(suspended_at),
        "a repeated suspension keeps the time"
    );
    let held = admin.delete_tenant(&created.id).await.expect_err("held for 30 days");
    assert!(held.is_conflict("delete_hold"), "{held:?}");
    let read = admin.tenant(&created.id).await.expect("the tenant");
    assert_eq!(
        (read.status.as_str(), read.suspended_at),
        ("suspended", Some(suspended_at))
    );
    assert!(
        teardown::delete_after(suspended_at).expect("a time").as_second() >= suspended_at + 31 * 86_400,
        "the sweep waits past the server's hold"
    );

    // Billing: a payment after a suspension resumes the tenant, and a plan change sets its limits.
    let resumed = admin.resume_tenant(&created.id).await.expect("resumed");
    assert_eq!((resumed.status.as_str(), resumed.suspended_at), ("active", None));
    let business = PlanLimits {
        hard_bytes: 500 * 1024 * 1024 * 1024,
        egress_bytes: 5000 * 1024 * 1024 * 1024,
        rate: 200,
        burst: 400,
    };
    let set = admin
        .set_quota(&created.id, &business)
        .await
        .expect("the plan's limits");
    assert_eq!(
        (set.hard_bytes, set.egress_bytes, set.rate, set.burst),
        (
            Some(business.hard_bytes),
            Some(business.egress_bytes),
            business.rate,
            business.burst
        )
    );
    let unknown: TenantId = "t_00000000000000000000000000".parse().expect("an id");
    assert!(admin.tenant(&unknown).await.expect_err("no such tenant").is_not_found());
}

/// The operator console's calls: the whole tenant list, the server's health, and limits an
/// operator chose, with no limit on the stored bytes.
async fn the_console_reads_the_tenants_and_the_health_and_sets_limits(
    ctx: &Context,
    server: &ServerUrl,
    created: &CreatedTenant,
) {
    let operator: OperatorToken = ctx.app_operator_token.parse().expect("a token");
    let admin = AdminClient::new(server, operator, Limits::default());

    let tenants = admin.tenants().await.expect("the tenants");
    assert!(
        tenants.iter().any(|tenant| tenant.id == ctx.tenant) && tenants.iter().any(|tenant| tenant.id == created.id),
        "the list holds every tenant: {tenants:?}"
    );
    let health = admin.health().await.expect("the health report");
    assert_eq!((health.metadata.as_str(), health.store.as_str()), ("ok", "ok"));

    let chosen = TenantLimits {
        hard_bytes: None,
        egress_bytes: Some(1024 * 1024 * 1024),
        rate: 7,
        burst: 9,
    };
    let set = admin.set_limits(&created.id, &chosen).await.expect("the limits");
    assert_eq!(
        TenantLimits::from(&set),
        chosen,
        "no limit is sent as null and kept as none"
    );
}

/// The server's event sink posted the batch with bob's join request to the app's address; the
/// harness hands that request to the hook as it came: its body, timestamp and signature. The event
/// is stored, a job is queued, and the worker queues one mail for each owner and admin of the
/// organization whose tenant it is, which the log mailer writes. The harness checks that log for
/// the secret, the ID token and the descriptor.
#[laravel::test(app = hosted_with_the_servers_secret)]
#[ignore = "needs a real server: run app/scripts/full-stack.sh"]
async fn the_servers_events_become_notices(app: Application) {
    // The app's log on standard error, as a deployment writes it: the harness reads it.
    let _log = app.init_logging().expect("the app's log");
    let ctx = context();
    let organization = create!(Organization {
        public_id: Organization::new_public_id(),
        name: "Full Stack Works",
    })
    .await
    .expect("an organization");
    let mut organization = organization;
    update!(organization {
        tenant_id: Some(ctx.tenant.to_string())
    })
    .await
    .expect("the tenant");
    let mut people = Vec::new();
    for (email, role) in [
        ("owner@example.test", Role::Owner),
        ("admin@example.test", Role::Admin),
        ("member@example.test", Role::Member),
    ] {
        let user = create!(User::factory() { email: email }).await.expect("an account");
        create!(Membership {
            organization_id: organization.id,
            user_id: user.id,
            role: role
        })
        .await
        .expect("a membership");
        people.push(user);
    }
    let delivery = &ctx.event_delivery;

    app.post("/hooks/cache")
        .header("content-type", "application/json")
        .header("oxabl-cache-timestamp", &delivery.timestamp)
        .header("oxabl-cache-signature", &delivery.signature)
        .body(delivery.body.clone())
        .await
        .assert_ok();

    let event = CacheEvent::first_where(CacheEvent::kind.eq("join_request.created"))
        .await
        .expect("a query")
        .expect("the join request's event");
    assert_eq!(event.tenant_id, ctx.tenant.to_string());
    assert_eq!(event.organization_id, Some(organization.id));
    let data: serde_json::Value = serde_json::from_str(&event.data).expect("the event's data");
    assert_eq!(data["request"], ctx.join_request.as_str());
    let queued = |name: &'static str| async move {
        db::table("jobs")
            .filter(col("payload").like(format!("%{name}%")))
            .count()
            .await
            .expect("a count")
    };
    assert_eq!(
        queued("notices.send").await,
        1,
        "one job for the event, waiting for a worker"
    );

    app.command("queue:work --max-jobs=1").await.assert_successful();
    assert_eq!(queued("notices.send").await, 0);
    let jobs = db::table("jobs").count().await.expect("a count");
    assert!(jobs >= 2, "a queued mail for the owner and one for the admin: {jobs}");
    let mailed: Vec<i64> = Notice::query()
        .filter(Notice::cache_event_id.eq(event.id))
        .order_by(Notice::user_id.asc())
        .pluck(Notice::user_id)
        .await
        .expect("the notices");
    assert_eq!(
        mailed,
        [people[0].id, people[1].id],
        "the owner and the admin, not the member"
    );

    app.command("queue:work --stop-when-empty").await.assert_successful();
    assert_eq!(db::table("jobs").count().await.expect("a count"), 0);
    assert_eq!(db::table("failed_jobs").count().await.expect("a count"), 0);
    let id_token_signature = ctx.join_id_token.rsplit('.').next().expect("a signature");
    assert!(id_token_signature.len() >= 20 && ctx.join_descriptor.len() >= 20);
    // The harness reads the log this test writes for these and for the subject.
    println!("notices-full-stack: mailed {}", mailed.len());
}
