//! `GET /orgs/{org}`: an organization's home. It says whether the organization has a tenant yet,
//! which the cache pages need, and what the account may do here.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use super::Current;
use crate::models::{Membership, OrganizationPolicy};

pub async fn show(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership,
    } = current;
    let members = Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .count()
        .await?;

    Ok(inertia::render(
        "Organization",
        props! {
            organization => props! {
                id => &organization.public_id,
                name => &organization.name,
                has_tenant => organization.tenant_id.is_some(),
                members => members,
            },
            role => membership.role,
            can => props! {
                manage_members => membership.can(OrganizationPolicy::manage_members, ()).await?,
                read_audit_log => membership.can(OrganizationPolicy::read_audit_log, ()).await?,
                set_up_sign_in => membership.can(OrganizationPolicy::set_up_sign_in, ()).await?,
            },
        },
    ))
}
