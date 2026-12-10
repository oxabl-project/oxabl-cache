//! What the hosted jobs' and the deletion's tests share: a hosted app with an operator token,
//! organizations with members, and what the app logs.

use std::io;
use std::sync::{Arc, Mutex};

use app::models::{Membership, Organization, Role, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

/// The app's operator token in these tests. Its secret part is long enough to mean a leak.
pub const OPERATOR_TOKEN: &str = "oxo_01jx5c3jtx4p3p5bbc9b91pfre_hostedjobsoperatorsecretofthetests";
/// The secret part of the operator token, which no log line, page or output may carry.
pub const OPERATOR_SECRET: &str = "hostedjobsoperatorsecretofthetests";

pub fn hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

pub fn self_hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

pub async fn account(email: &str) -> User {
    create!(User::factory() { email: email }).await.expect("an account")
}

pub async fn organization(name: &str, tenant: Option<&str>) -> Organization {
    create!(Organization {
        public_id: Organization::new_public_id(),
        name: name,
        tenant_id: tenant.map(str::to_owned),
    })
    .await
    .expect("an organization")
}

pub async fn join(organization: &Organization, user: &User, role: Role) {
    create!(Membership {
        organization_id: organization.id,
        user_id: user.id,
        role: role,
    })
    .await
    .expect("a membership");
}

/// An organization with one account in each role.
pub struct Team {
    pub organization: Organization,
    pub owner: User,
    pub admin: User,
    pub billing: User,
    pub member: User,
}

impl Team {
    pub async fn new(name: &str, tenant: Option<&str>) -> Self {
        let slug = name.to_lowercase().replace(' ', "-");
        let owner = account(&format!("owner@{slug}.example.test")).await;
        let admin = account(&format!("admin@{slug}.example.test")).await;
        let billing = account(&format!("billing@{slug}.example.test")).await;
        let member = account(&format!("member@{slug}.example.test")).await;
        let organization = organization(name, tenant).await;
        join(&organization, &owner, Role::Owner).await;
        join(&organization, &admin, Role::Admin).await;
        join(&organization, &billing, Role::Billing).await;
        join(&organization, &member, Role::Member).await;

        Self {
            organization,
            owner,
            admin,
            billing,
            member,
        }
    }

    pub fn path(&self, path: &str) -> String {
        format!("{}{path}", self.organization.path())
    }

    pub async fn fresh(&self) -> Option<Organization> {
        Organization::find(self.organization.id).await.expect("a query")
    }
}

/// A session in which `user` re-authenticated just now, with the second factor when it has one.
pub fn confirmed(user: &User) -> Value {
    json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second(),
        "second_factor": true,
    }})
}

/// The text of what the app logs while the guard lives, on this test's thread.
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    pub fn capture() -> (Self, tracing::subscriber::DefaultGuard) {
        let logs = Self::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();

        (logs, tracing::subscriber::set_default(subscriber))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("the log")).into_owned()
    }
}

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The view of `page` by `user` that follows `after`, as a browser opens it.
pub async fn view(
    app: &Application,
    user: &User,
    page: &str,
    after: &laravel::testing::TestResponse,
) -> laravel::testing::TestResponse {
    app.get(page)
        .acting_as(user)
        .with_cookies_from(after)
        .header("accept", "text/html")
        .await
}

/// The write held during a confirmation that a page view was handed (`held_write`), or null.
pub fn handed(view: &laravel::testing::TestResponse) -> Value {
    view.assert_ok();
    view.assert_inertia().prop("held_write").cloned().unwrap_or(Value::Null)
}
