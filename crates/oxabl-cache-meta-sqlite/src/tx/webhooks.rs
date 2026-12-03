//! Customer webhooks and their deliveries in the event outbox.

use super::SqliteTx;
use crate::db::{DbResult, RowExt, corrupt, int};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::event::{Event, EventKind, PendingEvent};
use oxabl_cache_core::domain::webhook::{
    DueWebhook, Webhook, WebhookState, kinds_text, parse_kinds,
};
use oxabl_cache_core::ids::{CacheId, EventId, PrincipalId, TenantId, WebhookId};
use oxabl_cache_core::ports::metadata::WebhooksTx;
use rusqlite::{OptionalExtension, params};

const COLUMNS: &str = "webhook_id, tenant_id, cache_id, url, secret, events, created_by, \
     created_at, last_attempt_at, last_status, failures, failing_since, retry_at, disabled_at";

fn webhook_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Webhook> {
    let events: String = row.get(5)?;
    Ok(Webhook {
        id: WebhookId::from_bytes(row.blob(0)?),
        tenant: TenantId::from_bytes(row.blob(1)?),
        cache: CacheId::from_bytes(row.blob(2)?),
        url: row.get(3)?,
        secret: row.get(4)?,
        events: parse_kinds(&events).ok_or_else(|| corrupt(5, "webhook events"))?,
        created_by: PrincipalId::from_bytes(row.blob(6)?),
        created_at: row.get(7)?,
        state: WebhookState {
            last_attempt_at: row.get(8)?,
            last_status: row.get(9)?,
            failures: row.small(10)?,
            failing_since: row.get(11)?,
            retry_at: row.get(12)?,
            disabled_at: row.get(13)?,
        },
    })
}

/// One due delivery and its webhook, as `due_webhooks` reads them.
fn due_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<(DueWebhook, PendingEvent)> {
    let kind: String = row.get(1)?;
    let pending = PendingEvent {
        event: Event {
            id: EventId::from_bytes(row.blob(0)?),
            kind: EventKind::parse(&kind).ok_or_else(|| corrupt(1, "event kind"))?,
            tenant: TenantId::from_bytes(row.blob(2)?),
            data: row.get(3)?,
            dedup_key: row.get(4)?,
            created_at: row.get(5)?,
        },
        attempts: row.small(6)?,
    };
    let hook = DueWebhook {
        id: WebhookId::from_bytes(row.blob(7)?),
        cache: CacheId::from_bytes(row.blob(8)?),
        url: row.get(9)?,
        secret: row.get(10)?,
        deliveries: Vec::new(),
    };
    Ok((hook, pending))
}

/// Rows ordered by webhook, gathered into one entry per webhook.
fn gather(rows: Vec<(DueWebhook, PendingEvent)>) -> Vec<DueWebhook> {
    let mut hooks: Vec<DueWebhook> = Vec::new();
    for (hook, pending) in rows {
        match hooks.last_mut() {
            Some(last) if last.id == hook.id => last.deliveries.push(pending),
            _ => {
                let mut hook = hook;
                hook.deliveries.push(pending);
                hooks.push(hook);
            }
        }
    }
    hooks
}

impl WebhooksTx for SqliteTx<'_> {
    fn insert_webhook(&mut self, webhook: &Webhook) -> Result<bool> {
        let state = &webhook.state;
        let changed = self
            .conn
            .prepare_cached(&format!(
                "INSERT INTO webhooks ({COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT DO NOTHING"
            ))
            .db()?
            .execute(params![
                webhook.id.as_bytes().as_slice(),
                webhook.tenant.as_bytes().as_slice(),
                webhook.cache.as_bytes().as_slice(),
                webhook.url,
                webhook.secret,
                kinds_text(&webhook.events),
                webhook.created_by.as_bytes().as_slice(),
                webhook.created_at,
                state.last_attempt_at,
                state.last_status,
                state.failures,
                state.failing_since,
                state.retry_at,
                state.disabled_at,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn webhooks_of(&self, cache: &CacheId) -> Result<Vec<Webhook>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM webhooks WHERE cache_id = ?1
                 ORDER BY created_at, webhook_id"
            ))
            .db()?;
        statement
            .query_map(params![cache.as_bytes().as_slice()], webhook_of)
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }

    fn webhook(&self, id: &WebhookId) -> Result<Option<Webhook>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM webhooks WHERE webhook_id = ?1"
            ))
            .db()?
            .query_row(params![id.as_bytes().as_slice()], webhook_of)
            .optional()
            .db()
    }

    fn any_webhook(&self) -> Result<bool> {
        self.conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM webhooks)")
            .db()?
            .query_row([], |row| row.get(0))
            .db()
    }

    fn delete_webhook(&mut self, cache: &CacheId, id: &WebhookId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM webhooks WHERE webhook_id = ?1 AND cache_id = ?2")
            .db()?
            .execute(params![
                id.as_bytes().as_slice(),
                cache.as_bytes().as_slice()
            ])
            .db()?;
        if changed == 1 {
            self.conn
                .prepare_cached("DELETE FROM event_outbox WHERE webhook_id = ?1")
                .db()?
                .execute(params![id.as_bytes().as_slice()])
                .db()?;
        }
        Ok(changed == 1)
    }

    fn set_webhook_state(&mut self, id: &WebhookId, state: &WebhookState) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE webhooks SET last_attempt_at = ?2, last_status = ?3, failures = ?4,
                     failing_since = ?5, retry_at = ?6, disabled_at = ?7
                 WHERE webhook_id = ?1",
            )
            .db()?
            .execute(params![
                id.as_bytes().as_slice(),
                state.last_attempt_at,
                state.last_status,
                state.failures,
                state.failing_since,
                state.retry_at,
                state.disabled_at,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn drop_webhook_deliveries(&mut self, id: &WebhookId) -> Result<u64> {
        let changed = self
            .conn
            .prepare_cached(
                "DELETE FROM event_outbox WHERE webhook_id = ?1 AND delivered_at IS NULL",
            )
            .db()?
            .execute(params![id.as_bytes().as_slice()])
            .db()?;
        Ok(changed as u64)
    }

    fn insert_webhook_delivery(&mut self, event: &Event, webhook: &WebhookId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO event_outbox (event_id, kind, tenant_id, data, dedup_key, created_at,
                     attempts, next_attempt_at, delivered_at, webhook_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?6, NULL, ?7)
                 ON CONFLICT DO NOTHING",
            )
            .db()?
            .execute(params![
                event.id.as_bytes().as_slice(),
                event.kind.name(),
                event.tenant.as_bytes().as_slice(),
                event.data,
                event.dedup_key,
                event.created_at,
                webhook.as_bytes().as_slice(),
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn due_webhooks(&self, now: i64, per_hook: usize, limit: usize) -> Result<Vec<DueWebhook>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "WITH due AS (
                     SELECT o.event_id, o.kind, o.tenant_id, o.data, o.dedup_key, o.created_at,
                         o.attempts, o.webhook_id,
                         ROW_NUMBER() OVER (PARTITION BY o.webhook_id
                             ORDER BY o.created_at, o.event_id) AS rank,
                         MIN(o.created_at) OVER (PARTITION BY o.webhook_id) AS oldest
                     FROM event_outbox o JOIN webhooks w ON w.webhook_id = o.webhook_id
                     WHERE o.delivered_at IS NULL AND o.webhook_id IS NOT NULL
                         AND o.next_attempt_at <= ?1 AND w.disabled_at IS NULL
                         AND (w.retry_at IS NULL OR w.retry_at <= ?1)
                 )
                 SELECT d.event_id, d.kind, d.tenant_id, d.data, d.dedup_key, d.created_at,
                     d.attempts, w.webhook_id, w.cache_id, w.url, w.secret
                 FROM due d JOIN webhooks w ON w.webhook_id = d.webhook_id
                 WHERE d.rank <= ?2
                 ORDER BY d.oldest, d.webhook_id, d.created_at, d.event_id
                 LIMIT ?3",
            )
            .db()?;
        let rows = statement
            .query_map(
                params![now, int(per_hook as u64), int(limit as u64)],
                due_of,
            )
            .db()?
            .collect::<rusqlite::Result<Vec<_>>>()
            .db()?;
        Ok(gather(rows))
    }

    fn undelivered_webhook_deliveries(&self) -> Result<u64> {
        self.conn
            .prepare_cached(
                "SELECT COUNT(*) FROM event_outbox
                 WHERE delivered_at IS NULL AND webhook_id IS NOT NULL",
            )
            .db()?
            .query_row([], |row| row.unsigned(0))
            .db()
    }
}
