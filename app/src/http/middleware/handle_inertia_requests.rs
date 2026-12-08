use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use crate::config::mode::AppMode;
use crate::http::member::{Member, Place};
use crate::models::{Membership, Organization, User};

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let session = request.session().ok();
        let place = Place::in_address(request);
        let shared = props! {
            name => laravel::config().app.name.clone(),
            status => session.and_then(|session| session.get::<String>("status")),
            signed_in => session.is_some_and(|session| Member::is_signed_in(session, &place)),
        };
        // Self-hosted there is no session guard and no account, and the props stay as they were.
        if !laravel::config().section::<AppMode>().hosted || session.is_none() {
            return Ok(shared);
        }
        let account: Option<User> = request.user().await?;
        let organization = match (&account, place.organization()) {
            (Some(account), Some(public_id)) => {
                let tenant_admin = session.is_some_and(|session| Member::holds_tenant_admin(session, &place));
                current_organization(account, public_id, tenant_admin).await?
            }
            _ => None,
        };

        Ok(shared.with("logged_in", account.is_some()).with("org", organization))
    }

    /// Every page is encrypted in the browser's history, so Back after sign-out shows nothing.
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}

/// The organization of an `/orgs/{org}` page and the account's role in it, for the bar; `None`
/// for someone who is not a member. `tenant_admin` says whether the person's cache session here was
/// opened with `tenant:admin`, so the bar may link the tenant's sign-in settings.
async fn current_organization(
    account: &User,
    public_id: &str,
    tenant_admin: bool,
) -> laravel::Result<Option<serde_json::Value>> {
    let Some(organization) = Organization::first_where(Organization::public_id.eq(public_id)).await? else {
        return Ok(None);
    };
    let membership = Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::user_id.eq(account.id))
        .first()
        .await?;

    Ok(membership.map(|membership| {
        json!({
            "id": organization.public_id,
            "name": organization.name,
            "role": membership.role,
            "has_tenant": organization.tenant_id.is_some(),
            "deleting": organization.is_deleting(),
            "tenant_admin": tenant_admin && organization.tenant_id.is_some(),
        })
    }))
}
