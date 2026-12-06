//! `GET /orgs/{org}/audit-log`: what was done in the organization, newest first, 50 a page, for an
//! owner and an admin. `?before=<id>` is the page older than that row of this organization.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::Value;

use super::Current;
use crate::http::cursor::{self, CursorQuery, PAGE_SIZE};
use crate::models::{AuditEntry, OrganizationPolicy, User};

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

pub async fn index(current: Current, Query(query): Query<CursorQuery>) -> laravel::Result<Page> {
    let Current {
        organization,
        membership,
    } = current;
    membership.authorize(OrganizationPolicy::read_audit_log, ()).await?;
    let before = cursor::parse(query.before.as_deref())?;
    let mut read = AuditEntry::query().filter(AuditEntry::organization_id.eq(organization.id));
    if let Some(before) = before {
        // A cursor is the last row of an earlier page, so it is one of this organization's rows.
        if read.clone().filter(AuditEntry::id.eq(before)).first().await?.is_none() {
            return Err(laravel::abort(404));
        }
        read = read.filter(AuditEntry::id.lt(before));
    }
    let (entries, older) = cursor::split(
        read.order_by(AuditEntry::id.desc()).limit(PAGE_SIZE + 1).get().await?,
        |entry| entry.id,
    );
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
            older => older,
            newest => before.is_none(),
        },
    ))
}
