//! `GET /orgs/{org}/audit-log`: what was done in the organization, newest first, for an owner and
//! an admin.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::Value;

use super::Current;
use crate::models::{AuditEntry, OrganizationPolicy, User};

/// The most entries the page shows.
pub const ENTRIES_MAX: u64 = 200;

#[derive(Serialize)]
struct EntryRow {
    id: i64,
    at: Timestamp,
    /// The actor's name and email, or `None` when the account is gone.
    actor: Option<String>,
    action: String,
    target: String,
    details: Value,
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let Current {
        organization,
        membership,
    } = current;
    membership.authorize(OrganizationPolicy::read_audit_log, ()).await?;
    let entries = AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(organization.id))
        .order_by(AuditEntry::id.desc())
        .limit(ENTRIES_MAX)
        .get()
        .await?;
    let actors = User::query()
        .filter(User::id.is_in(entries.iter().filter_map(|entry| entry.actor_id)))
        .get()
        .await?;

    let rows: Vec<EntryRow> = entries
        .into_iter()
        .map(|entry| EntryRow {
            id: entry.id,
            at: entry.created_at,
            actor: entry
                .actor_id
                .and_then(|id| actors.iter().find(|actor| actor.id == id))
                .map(|actor| format!("{} <{}>", actor.name, actor.email)),
            action: entry.action,
            target: entry.target,
            details: entry.details,
        })
        .collect();

    Ok(inertia::render(
        "AuditLog",
        props! {
            organization => props! { id => &organization.public_id, name => &organization.name },
            entries => rows,
            entries_max => ENTRIES_MAX,
        },
    ))
}
