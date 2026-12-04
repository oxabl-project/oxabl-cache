//! What the notice tests share: a hosted app that holds the event sink's secret, organizations
//! with a tenant and one account in each role, and signed batches as the cache server sends them.

use app::models::{Membership, Organization, Role, User};
use hmac::{Hmac, KeyInit, Mac};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use sha2::Sha256;

/// The `[notify]` secret the app and the "server" share.
pub const SECRET: &str = "notify-secret-0123456789abcdef0123456789abcdef";
pub const TENANT: &str = "t_0123456789abcdefghjkmnpqrs";
pub const OTHER_TENANT: &str = "t_srqpnmkjhgfedcba9876543210";
pub const UNKNOWN_TENANT: &str = "t_zzzzzzzzzzzzzzzzzzzzzzzzzz";
pub const CACHE: &str = "c_1xj5c3jtx4p3p5bbc9b91pfreh";

/// The hosted service with the event sink's secret.
pub fn hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", SECRET)
        .with_env("CACHE_EVENTS_PER_MINUTE", "1000")
        .with_env("ACCOUNT_ATTEMPTS_PER_MINUTE", "100")
        .create()
}

/// The hosted service with a throttle of three requests a minute on the hook.
pub fn hosted_with_a_small_throttle() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", SECRET)
        .with_env("CACHE_EVENTS_PER_MINUTE", "3")
        .create()
}

/// The secret before the last rotation.
pub const PREVIOUS_SECRET: &str = "previous-notify-secret-fedcba9876543210fedcba98";

/// The hosted service during a rotation: the new secret and the previous one.
pub fn hosted_while_rotating() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", SECRET)
        .with_env("CACHE_EVENTS_PREVIOUS_SECRET", PREVIOUS_SECRET)
        .create()
}

/// The hosted service with only a previous secret, as a half-done configuration has.
pub fn hosted_with_only_a_previous_secret() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", "")
        .with_env("CACHE_EVENTS_PREVIOUS_SECRET", PREVIOUS_SECRET)
        .create()
}

/// The hosted service without the secret.
pub fn hosted_without_a_secret() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", "")
        .create()
}

/// The hosted service with a secret shorter than the server allows.
pub fn hosted_with_a_short_secret() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("CACHE_EVENTS_SECRET", "short-secret")
        .create()
}

/// A self-hosted install, with the secret set anyway.
pub fn self_hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("CACHE_EVENTS_SECRET", SECRET)
        .create()
}

pub async fn account(email: &str) -> User {
    create!(User::factory() { email: email }).await.expect("an account")
}

/// An organization whose tenant is `tenant`, with one account in each role.
pub struct Team {
    pub organization: Organization,
    pub owner: User,
    pub admin: User,
    pub billing: User,
    pub member: User,
}

impl Team {
    pub async fn new(tenant: &str) -> Self {
        Self::named(tenant, "").await
    }

    /// Another team, with accounts `owner<suffix>@example.test` and so on.
    pub async fn named(tenant: &str, suffix: &str) -> Self {
        let organization = create!(Organization {
            public_id: Organization::new_public_id(),
            name: "Example Works",
        })
        .await
        .expect("an organization");
        let mut organization = organization;
        update!(organization {
            tenant_id: Some(tenant.to_owned())
        })
        .await
        .expect("the tenant");
        let owner = account(&format!("owner{suffix}@example.test")).await;
        let admin = account(&format!("admin{suffix}@example.test")).await;
        let billing = account(&format!("billing{suffix}@example.test")).await;
        let member = account(&format!("member{suffix}@example.test")).await;
        for (user, role) in [
            (&owner, Role::Owner),
            (&admin, Role::Admin),
            (&billing, Role::Billing),
            (&member, Role::Member),
        ] {
            join(&organization, user, role).await;
        }

        Self {
            organization,
            owner,
            admin,
            billing,
            member,
        }
    }

    pub fn user(&self, role: Role) -> &User {
        match role {
            Role::Owner => &self.owner,
            Role::Admin => &self.admin,
            Role::Billing => &self.billing,
            Role::Member => &self.member,
        }
    }

    pub fn path(&self, path: &str) -> String {
        format!("{}{path}", self.organization.path())
    }
}

pub async fn join(organization: &Organization, user: &User, role: Role) -> Membership {
    create!(Membership {
        organization_id: organization.id,
        user_id: user.id,
        role: role,
    })
    .await
    .expect("a membership")
}

/// An event id: `e_` and 26 base32 characters, made of `n`.
pub fn event_id(n: u8) -> String {
    format!("e_{n:026}")
}

/// One event as the server sends it.
pub fn event(n: u8, kind: &str, tenant: &str, data: Value) -> Value {
    json!({
        "id": event_id(n),
        "kind": kind,
        "tenant": tenant,
        "created_at": laravel::now().timestamp().as_second(),
        "data": data,
    })
}

pub fn join_request(n: u8, tenant: &str) -> Value {
    event(
        n,
        "join_request.created",
        tenant,
        json!({"tenant": tenant, "cache": CACHE, "request": "j_4bc94zd22x0b304ksd4pxjm1z4", "principal": "p_0000000000000000000000000a"}),
    )
}

pub fn batch(events: &[Value]) -> String {
    json!({ "events": events }).to_string()
}

/// `v1=` and the hex HMAC-SHA256 under `secret` of `<timestamp>.<body>`.
pub fn signature(secret: &str, timestamp: &str, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("a key");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body.as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("v1={hex}")
}

pub fn now() -> String {
    laravel::now().timestamp().as_second().to_string()
}

/// Posts `body` with these headers, each only when given.
pub async fn post(app: &Application, body: &str, timestamp: Option<&str>, signature: Option<&str>) -> TestResponse {
    let mut request = app.post("/hooks/cache").header("content-type", "application/json");
    if let Some(timestamp) = timestamp {
        request = request.header("oxabl-cache-timestamp", timestamp);
    }
    if let Some(signature) = signature {
        request = request.header("oxabl-cache-signature", signature);
    }
    request.body(body.to_owned()).await
}

/// Posts `body` signed now with the shared secret, as the server does.
pub async fn deliver(app: &Application, body: &str) -> TestResponse {
    let timestamp = now();
    post(app, body, Some(&timestamp), Some(&signature(SECRET, &timestamp, body))).await
}
