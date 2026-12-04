//! What the organization tests share: a hosted app, accounts, and organizations with members.

use app::models::{Membership, Organization, Role, User};
use laravel::model::create;
use laravel::testing::prelude::*;

/// The password of every account the factory makes.
pub const PASSWORD: &str = "password";

/// The hosted service, with a small invitation throttle.
pub fn hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("INVITATIONS_PER_HOUR", "5")
        .with_env("ACCOUNT_ATTEMPTS_PER_MINUTE", "100")
        .create()
}

/// The hosted service, with a small throttle on opening and accepting invitation links.
pub fn hosted_with_few_attempts() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("ACCOUNT_ATTEMPTS_PER_MINUTE", "3")
        .create()
}

/// A self-hosted install: no accounts and no organizations.
pub fn self_hosted() -> Application {
    app::testing::configure().with_env("HOSTED", "false").create()
}

/// A verified account.
pub async fn account(email: &str) -> User {
    create!(User::factory() { email: email }).await.expect("an account")
}

/// An account that has not opened its verification link.
pub async fn unverified_account(email: &str) -> User {
    create!(User::factory().unverified() { email: email })
        .await
        .expect("an account")
}

/// An organization with `owner` as its one owner, and no tenant yet.
pub async fn organization(owner: &User, name: &str) -> Organization {
    let organization = create!(Organization {
        public_id: Organization::new_public_id(),
        name: name,
    })
    .await
    .expect("an organization");
    join(&organization, owner, Role::Owner).await;

    organization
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

pub async fn membership_in(organization: &Organization, user: &User) -> Membership {
    Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::user_id.eq(user.id))
        .first()
        .await
        .expect("a query")
        .expect("a membership")
}

pub async fn role_of(organization: &Organization, user: &User) -> Option<Role> {
    Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::user_id.eq(user.id))
        .first()
        .await
        .expect("a query")
        .map(|membership| membership.role)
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
    pub async fn new() -> Self {
        Self::numbered(0).await
    }

    /// Another team, with accounts of its own: `owner<n>@example.test` and so on.
    pub async fn numbered(n: usize) -> Self {
        let suffix = if n == 0 { String::new() } else { n.to_string() };
        let owner = account(&format!("owner{suffix}@example.test")).await;
        let admin = account(&format!("admin{suffix}@example.test")).await;
        let billing = account(&format!("billing{suffix}@example.test")).await;
        let member = account(&format!("member{suffix}@example.test")).await;
        let organization = organization(&owner, "Example Works").await;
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

    pub fn user(&self, role: Role) -> &User {
        match role {
            Role::Owner => &self.owner,
            Role::Admin => &self.admin,
            Role::Billing => &self.billing,
            Role::Member => &self.member,
        }
    }

    pub async fn membership(&self, role: Role) -> Membership {
        membership_in(&self.organization, self.user(role)).await
    }
}
