//! Organizations: the list and a new one, an organization's home, its members and their roles, its
//! invitations and its audit log. Every `/orgs/{org}` route first finds the organization and the
//! account's membership in it; someone who is not a member gets 404, never 403.

pub mod accept;
pub mod audit_log;
pub mod deletion;
pub mod home;
pub mod invitation_mail;
pub mod invitation_resends;
pub mod invitations;
pub mod limits;
pub mod list;
pub mod members;

use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::http::{Next, middleware};
use laravel::model::update;
use laravel::prelude::*;

use crate::http::member::OrgPlace;
use crate::models::{Membership, Organization, Role, User};

/// The organization of an `/orgs/{org}` request and the account's membership in it.
#[derive(Clone, Debug)]
pub struct Current {
    pub organization: Organization,
    pub membership: Membership,
}

impl<S: Send + Sync> FromRequestParts<S> for Current {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(|| laravel::abort(404))
    }
}

/// Finds the organization of `{org}` and the logged-in account's membership in it, or answers
/// 404. The member's cache pages under it take the organization's tenant from here. A deleting
/// organization offers only its account pages (`deletion::open_while_deleting`).
#[middleware]
pub async fn in_organization(mut request: Request, next: Next) -> laravel::Result<Response> {
    let public_id = request.route("org").unwrap_or_default().to_owned();
    let user: Option<User> = request.user().await?;
    let (Some(user), true) = (user, Organization::is_public_id(&public_id)) else {
        return Err(laravel::abort(404));
    };
    let Some(organization) = Organization::first_where(Organization::public_id.eq(&public_id)).await? else {
        return Err(laravel::abort(404));
    };
    let Some(membership) = membership_of(&organization, user.id).await? else {
        return Err(laravel::abort(404));
    };

    if organization.is_deleting() {
        let rest = request
            .uri()
            .path()
            .strip_prefix(&organization.path())
            .unwrap_or_default();
        if !deletion::open_while_deleting(rest) {
            return deletion::closed(&request, &organization);
        }
    }

    let tenant = organization.tenant_id.as_deref().and_then(|tenant| tenant.parse().ok());
    request.extensions_mut().insert(OrgPlace { public_id, tenant });
    request.extensions_mut().insert(Current {
        organization,
        membership,
    });

    Ok(next.run(request).await)
}

pub async fn membership_of(organization: &Organization, user_id: i64) -> laravel::Result<Option<Membership>> {
    Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::user_id.eq(user_id))
        .first()
        .await
}

/// The organizations an account is in, with its role in each, by name.
pub async fn organizations_of(user: &User) -> laravel::Result<Vec<(Organization, Role)>> {
    let memberships = Membership::query()
        .filter(Membership::user_id.eq(user.id))
        .get()
        .await?;
    let organizations = Organization::query()
        .filter(Organization::id.is_in(memberships.iter().map(|membership| membership.organization_id)))
        .order_by(Organization::name.asc())
        .get()
        .await?;

    Ok(organizations
        .into_iter()
        .filter_map(|organization| {
            let role = memberships
                .iter()
                .find(|membership| membership.organization_id == organization.id)?
                .role;
            Some((organization, role))
        })
        .collect())
}

/// Writes the organization's row inside the caller's transaction, so two changes to one
/// organization's owners or invitations wait for each other before they count rows.
pub async fn hold(organization: &Organization) -> laravel::Result<()> {
    update!(Organization::query().filter(Organization::id.eq(organization.id)) {
        updated_at: laravel::now(),
    })
    .await?;

    Ok(())
}

/// How many owners the organization has now.
pub async fn owner_count(organization: &Organization) -> laravel::Result<u64> {
    Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .filter(Membership::role.eq(Role::Owner))
        .count()
        .await
}
