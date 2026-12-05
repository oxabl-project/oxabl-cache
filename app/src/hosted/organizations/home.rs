//! `GET /orgs/{org}`: an organization's home. It says whether the organization has a tenant yet,
//! which the cache pages need, what the account may do here, this month's usage for those who
//! read it, and whether the organization is being deleted.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use super::Current;
use crate::hosted::usage;
use crate::models::{Membership, Organization, OrganizationPolicy};

#[derive(Serialize)]
struct Metric {
    metric: String,
    value: i64,
}

#[derive(Serialize)]
struct Usage {
    month: String,
    /// Unix seconds; `None` before the first read of the month.
    read_at: Option<i64>,
    metrics: Vec<Metric>,
}

/// This month's usage of an organization with a tenant; `None` without one.
async fn usage_of(organization: &Organization) -> laravel::Result<Option<Usage>> {
    if organization.tenant_id.is_none() {
        return Ok(None);
    }
    let month = usage::month_of(usage::today());
    let (metrics, read_at) = match usage::of(organization, &month).await? {
        Some((metrics, read_at)) => (metrics, Some(read_at.as_second())),
        None => (Vec::new(), None),
    };

    Ok(Some(Usage {
        month,
        read_at,
        metrics: metrics
            .into_iter()
            .map(|(metric, value)| Metric { metric, value })
            .collect(),
    }))
}

pub async fn show(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership,
    } = current;
    let members = Membership::query()
        .filter(Membership::organization_id.eq(organization.id))
        .count()
        .await?;
    let read_usage = membership.can(OrganizationPolicy::read_usage, ()).await?;
    let usage = if read_usage {
        usage_of(&organization).await?
    } else {
        None
    };

    Ok(inertia::render(
        "Organization",
        props! {
            organization => props! {
                id => &organization.public_id,
                name => &organization.name,
                has_tenant => organization.tenant_id.is_some(),
                members => members,
                deleting => organization.is_deleting(),
                delete_after => organization.delete_after.map(|at| at.as_second()),
            },
            role => membership.role,
            usage => usage,
            can => props! {
                manage_members => membership.can(OrganizationPolicy::manage_members, ()).await?,
                read_audit_log => membership.can(OrganizationPolicy::read_audit_log, ()).await?,
                set_up_sign_in => membership.can(OrganizationPolicy::set_up_sign_in, ()).await?,
                read_usage => read_usage,
                delete => membership.can(OrganizationPolicy::delete, ()).await?,
            },
        },
    ))
}
