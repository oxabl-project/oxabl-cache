//! `GET /orgs`, `GET /orgs/create` and `POST /orgs`: the account's organizations, and a new one
//! with the account as its owner.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::json;

use super::organizations_of;
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::{AuditAction, AuditEntry, Membership, Organization, Role, User};

#[derive(Serialize)]
pub struct OrganizationRow {
    id: String,
    name: String,
    role: Role,
    has_tenant: bool,
}

/// The account's organizations, as the list and the account page show them.
pub async fn rows_of(user: &User) -> laravel::Result<Vec<OrganizationRow>> {
    Ok(organizations_of(user)
        .await?
        .into_iter()
        .map(|(organization, role)| OrganizationRow {
            id: organization.public_id,
            name: organization.name,
            role,
            has_tenant: organization.tenant_id.is_some(),
        })
        .collect())
}

/// A person in one organization goes straight to it; in several, picks one; in none, may make one.
/// A visit to an organization is a full page load, so each organization's page policy follows.
pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let rows = rows_of(&user).await?;
    if let [only] = rows.as_slice() {
        return Ok(Response::new(inertia::location(format!("/orgs/{}", only.id))?));
    }

    Ok(inertia::render("Organizations", props! { organizations => rows }).into_response())
}

pub async fn create() -> Page {
    inertia::render("OrganizationCreate", props! {})
}

#[laravel::input]
#[validate(authenticated)]
pub struct NewOrganization {
    #[validate(required, max_length(100))]
    name: String,
}

/// The organization starts with no tenant: its identity provider is set up later.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewOrganization>,
) -> laravel::Result<Response> {
    let name = form.name.trim();
    if name.is_empty() {
        invalid!(name => "The name is required.");
    }
    let organization = db::transaction(async |_| {
        let organization = create!(Organization {
            public_id: Organization::new_public_id(),
            name: name,
        })
        .await?;
        create!(Membership {
            organization_id: organization.id,
            user_id: user.id,
            role: Role::Owner,
        })
        .await?;
        AuditEntry::record(
            organization.id,
            Some(user.id),
            AuditAction::OrganizationCreated,
            &organization.name,
            json!({ "public_id": organization.public_id }),
        )
        .await?;

        Ok(organization)
    })
    .await?;

    inertia::flash(
        "notice",
        Notice::ok(format!("{} is created. You are its owner.", organization.name)),
    )?;

    Ok(Response::new(inertia::location(organization.path())?))
}
