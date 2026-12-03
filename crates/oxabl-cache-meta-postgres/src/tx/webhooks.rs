//! Customer webhooks and their deliveries in the event outbox.

use super::{PgTx, RowExt, args, int};
use oxabl_cache_core::domain::event::{Event, EventKind, PendingEvent};
use oxabl_cache_core::domain::webhook::{
    DueWebhook, Webhook, WebhookState, kinds_text, parse_kinds,
};
use oxabl_cache_core::ids::{CacheId, EventId, PrincipalId, TenantId, WebhookId};
use oxabl_cache_core::ports::metadata::WebhooksTx;
use oxabl_cache_core::{Error, Result};
use tokio_postgres::Row;

const COLUMNS: &str = "webhook_id, tenant_id, cache_id, url, secret, events, created_by, \
     created_at, last_attempt_at, last_status, failures, failing_since, retry_at, disabled_at";

fn webhook_of(row: &Row) -> Result<Webhook> {
    Ok(Webhook {
        id: WebhookId::from_bytes(row.blob(0)?),
        tenant: TenantId::from_bytes(row.blob(1)?),
        cache: CacheId::from_bytes(row.blob(2)?),
        url: row.text(3)?,
        secret: row.text(4)?,
        events: parse_kinds(&row.text(5)?)
            .ok_or_else(|| Error::internal("stored webhook events are malformed"))?,
        created_by: PrincipalId::from_bytes(row.blob(6)?),
        created_at: row.int(7)?,
        state: WebhookState {
            last_attempt_at: row.opt_int(8)?,
            last_status: row.opt_text(9)?,
            failures: row.small(10)?,
            failing_since: row.opt_int(11)?,
            retry_at: row.opt_int(12)?,
            disabled_at: row.opt_int(13)?,
        },
    })
}

/// One due delivery and its webhook, as `due_webhooks` reads them.
fn due_of(row: &Row) -> Result<(DueWebhook, PendingEvent)> {
    let pending = PendingEvent {
        event: Event {
            id: EventId::from_bytes(row.blob(0)?),
            kind: EventKind::parse(&row.text(1)?)
                .ok_or_else(|| Error::internal("stored event kind is malformed"))?,
            tenant: TenantId::from_bytes(row.blob(2)?),
            data: row.text(3)?,
            dedup_key: row.text(4)?,
            created_at: row.int(5)?,
        },
        attempts: row.small(6)?,
    };
    let hook = DueWebhook {
        id: WebhookId::from_bytes(row.blob(7)?),
        cache: CacheId::from_bytes(row.blob(8)?),
        url: row.text(9)?,
        secret: row.text(10)?,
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

fn limit_of(limit: usize) -> i64 {
    int(u64::try_from(limit).unwrap_or(u64::MAX))
}

impl WebhooksTx for PgTx<'_> {
    fn insert_webhook(&mut self, webhook: &Webhook) -> Result<bool> {
        let state = &webhook.state;
        let changed = self.execute(
            &format!(
                "INSERT INTO webhooks ({COLUMNS})
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
                 ON CONFLICT DO NOTHING"
            ),
            args![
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
                i64::from(state.failures),
                state.failing_since,
                state.retry_at,
                state.disabled_at,
            ],
        )?;
        Ok(changed == 1)
    }

    fn webhooks_of(&self, cache: &CacheId) -> Result<Vec<Webhook>> {
        self.query(
            &format!(
                "SELECT {COLUMNS} FROM webhooks WHERE cache_id = $1
                 ORDER BY created_at, webhook_id"
            ),
            args![cache.as_bytes().as_slice()],
        )?
        .iter()
        .map(webhook_of)
        .collect()
    }

    fn webhook(&self, id: &WebhookId) -> Result<Option<Webhook>> {
        self.query_opt(
            &format!("SELECT {COLUMNS} FROM webhooks WHERE webhook_id = $1"),
            args![id.as_bytes().as_slice()],
        )?
        .as_ref()
        .map(webhook_of)
        .transpose()
    }

    fn any_webhook(&self) -> Result<bool> {
        self.query_one("SELECT EXISTS (SELECT 1 FROM webhooks)", args![])?
            .flag(0)
    }

    fn delete_webhook(&mut self, cache: &CacheId, id: &WebhookId) -> Result<bool> {
        let changed = self.execute(
            "DELETE FROM webhooks WHERE webhook_id = $1 AND cache_id = $2",
            args![id.as_bytes().as_slice(), cache.as_bytes().as_slice()],
        )?;
        if changed == 1 {
            self.execute(
                "DELETE FROM event_outbox WHERE webhook_id = $1",
                args![id.as_bytes().as_slice()],
            )?;
        }
        Ok(changed == 1)
    }

    fn set_webhook_state(&mut self, id: &WebhookId, state: &WebhookState) -> Result<bool> {
        let changed = self.execute(
            "UPDATE webhooks SET last_attempt_at = $2, last_status = $3, failures = $4,
                 failing_since = $5, retry_at = $6, disabled_at = $7
             WHERE webhook_id = $1",
            args![
                id.as_bytes().as_slice(),
                state.last_attempt_at,
                state.last_status,
                i64::from(state.failures),
                state.failing_since,
                state.retry_at,
                state.disabled_at,
            ],
        )?;
        Ok(changed == 1)
    }

    fn drop_webhook_deliveries(&mut self, id: &WebhookId) -> Result<u64> {
        self.execute(
            "DELETE FROM event_outbox WHERE webhook_id = $1 AND delivered_at IS NULL",
            args![id.as_bytes().as_slice()],
        )
    }

    fn insert_webhook_delivery(&mut self, event: &Event, webhook: &WebhookId) -> Result<bool> {
        let changed = self.execute(
            "INSERT INTO event_outbox (event_id, kind, tenant_id, data, dedup_key, created_at,
                 attempts, next_attempt_at, delivered_at, webhook_id)
             VALUES ($1, $2, $3, $4, $5, $6, 0, $6, NULL, $7)
             ON CONFLICT DO NOTHING",
            args![
                event.id.as_bytes().as_slice(),
                event.kind.name(),
                event.tenant.as_bytes().as_slice(),
                event.data,
                event.dedup_key,
                event.created_at,
                webhook.as_bytes().as_slice(),
            ],
        )?;
        Ok(changed == 1)
    }

    fn due_webhooks(&self, now: i64, per_hook: usize, limit: usize) -> Result<Vec<DueWebhook>> {
        let rows = self
            .query(
                "WITH due AS (
                     SELECT o.event_id, o.kind, o.tenant_id, o.data, o.dedup_key, o.created_at,
                         o.attempts, o.webhook_id,
                         ROW_NUMBER() OVER (PARTITION BY o.webhook_id
                             ORDER BY o.created_at, o.event_id) AS rank,
                         MIN(o.created_at) OVER (PARTITION BY o.webhook_id) AS oldest
                     FROM event_outbox o JOIN webhooks w ON w.webhook_id = o.webhook_id
                     WHERE o.delivered_at IS NULL AND o.webhook_id IS NOT NULL
                         AND o.next_attempt_at <= $1 AND w.disabled_at IS NULL
                         AND (w.retry_at IS NULL OR w.retry_at <= $1)
                 )
                 SELECT d.event_id, d.kind, d.tenant_id, d.data, d.dedup_key, d.created_at,
                     d.attempts, w.webhook_id, w.cache_id, w.url, w.secret
                 FROM due d JOIN webhooks w ON w.webhook_id = d.webhook_id
                 WHERE d.rank <= $2
                 ORDER BY d.oldest, d.webhook_id, d.created_at, d.event_id
                 LIMIT $3",
                args![now, limit_of(per_hook), limit_of(limit)],
            )?
            .iter()
            .map(due_of)
            .collect::<Result<Vec<_>>>()?;
        Ok(gather(rows))
    }

    fn undelivered_webhook_deliveries(&self) -> Result<u64> {
        self.query_one(
            "SELECT COUNT(*) FROM event_outbox
             WHERE delivered_at IS NULL AND webhook_id IS NOT NULL",
            args![],
        )?
        .unsigned(0)
    }
}
