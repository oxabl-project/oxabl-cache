//! Raising events: each one is written to the outbox in the transaction of the change it
//! reports: for the event sink only when one is configured, and for each customer webhook
//! that hears of it in any case.

use crate::domain::admin_invite::{AdminBound, AdminVia};
use crate::domain::event::{Event, EventData, EventKind};
use crate::error::Result;
use crate::ids::{CacheId, EventId, TenantId};
use crate::ports::MetaTx;

/// Writes an event to the outbox when `on`. `dedup` names the event a second one of the
/// same key would repeat; without it every event is new. Returns whether it was written.
pub(crate) fn raise(
    tx: &mut dyn MetaTx,
    on: bool,
    kind: EventKind,
    tenant: TenantId,
    data: EventData,
    dedup: Option<String>,
    now: i64,
) -> Result<bool> {
    if !on {
        return Ok(false);
    }
    let id = EventId::random();
    let event = Event {
        id,
        kind,
        tenant,
        data: data.finish(),
        dedup_key: dedup.unwrap_or_else(|| format!("{}:{id}", kind.name())),
        created_at: now,
    };
    tx.insert_event(&event)
}

/// Raises `admin.bound` for a new tenant administrator.
pub(crate) fn raise_admin_bound(
    tx: &mut dyn MetaTx,
    on: bool,
    bound: &AdminBound,
    now: i64,
) -> Result<bool> {
    let data = EventData::new()
        .text("tenant", &bound.tenant.to_string())
        .text("principal", &bound.principal.to_string());
    let data = match bound.via {
        AdminVia::Invite { invite, created_by } => data
            .text("via", "invite")
            .text("invite", &invite.to_string())
            .text("invited_by", &created_by.to_string()),
        AdminVia::Promotion { by } => data.text("via", "promotion").text("by", &by.to_string()),
        AdminVia::TenantCreation { operator } => data
            .text("via", "tenant_creation")
            .text("operator", &operator.to_string()),
        AdminVia::Operator { operator } => data
            .text("via", "operator")
            .text("operator", &operator.to_string()),
    };
    raise(tx, on, EventKind::AdminBound, bound.tenant, data, None, now)
}

/// Adds a delivery to each webhook of `cache` that hears of `kind`, whether or not an event
/// sink is configured. `data` is all its receiver gets; `dedup` names the event, and each
/// delivery's key adds the webhook to it. Returns how many it added.
pub(crate) fn fan_out(
    tx: &mut dyn MetaTx,
    kind: EventKind,
    tenant: TenantId,
    cache: &CacheId,
    data: EventData,
    dedup: &str,
    now: i64,
) -> Result<u64> {
    let data = data.finish();
    let mut added = 0;
    for hook in tx.webhooks_of(cache)? {
        if !hook.hears(kind) {
            continue;
        }
        let event = Event {
            id: EventId::random(),
            kind,
            tenant,
            data: data.clone(),
            dedup_key: format!("{dedup}:{}", hook.id),
            created_at: now,
        };
        if tx.insert_webhook_delivery(&event, &hook.id)? {
            added += 1;
        }
    }
    Ok(added)
}
