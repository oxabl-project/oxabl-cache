//! The outbox of the event sink and the threshold marks.

use super::{PgTx, RowExt, args, int};
use oxabl_cache_core::domain::event::{Event, EventKind, ExpiringToken, PendingEvent};
use oxabl_cache_core::ids::{CredentialId, EventId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::EventsTx;
use oxabl_cache_core::{Error, Result};
use tokio_postgres::Row;

fn pending_of(row: &Row) -> Result<PendingEvent> {
    let kind = row.text(1)?;
    Ok(PendingEvent {
        event: Event {
            id: EventId::from_bytes(row.blob(0)?),
            kind: EventKind::parse(&kind)
                .ok_or_else(|| Error::internal("stored event kind is malformed"))?,
            tenant: TenantId::from_bytes(row.blob(2)?),
            data: row.text(3)?,
            dedup_key: row.text(4)?,
            created_at: row.int(5)?,
        },
        attempts: row.small(6)?,
    })
}

fn limit_of(limit: usize) -> i64 {
    int(u64::try_from(limit).unwrap_or(u64::MAX))
}

impl EventsTx for PgTx<'_> {
    fn insert_event(&mut self, event: &Event) -> Result<bool> {
        let changed = self.execute(
            "INSERT INTO event_outbox (event_id, kind, tenant_id, data, dedup_key, created_at,
                 attempts, next_attempt_at, delivered_at)
             VALUES ($1, $2, $3, $4, $5, $6, 0, $6, NULL)
             ON CONFLICT DO NOTHING",
            args![
                event.id.as_bytes().as_slice(),
                event.kind.name(),
                event.tenant.as_bytes().as_slice(),
                event.data,
                event.dedup_key,
                event.created_at,
            ],
        )?;
        Ok(changed == 1)
    }

    fn due_events(&self, now: i64, limit: usize) -> Result<Vec<PendingEvent>> {
        self.query(
            "SELECT event_id, kind, tenant_id, data, dedup_key, created_at, attempts
             FROM event_outbox
             WHERE delivered_at IS NULL AND webhook_id IS NULL AND next_attempt_at <= $1
             ORDER BY created_at, event_id LIMIT $2",
            args![now, limit_of(limit)],
        )?
        .iter()
        .map(pending_of)
        .collect()
    }

    fn mark_events_delivered(&mut self, ids: &[EventId], now: i64) -> Result<u64> {
        let mut marked = 0;
        for id in ids {
            marked += self.execute(
                "UPDATE event_outbox SET delivered_at = $2
                 WHERE event_id = $1 AND delivered_at IS NULL",
                args![id.as_bytes().as_slice(), now],
            )?;
        }
        Ok(marked)
    }

    fn defer_event(&mut self, id: &EventId, attempts: u32, next_attempt_at: i64) -> Result<bool> {
        let changed = self.execute(
            "UPDATE event_outbox SET attempts = $2, next_attempt_at = $3
             WHERE event_id = $1 AND delivered_at IS NULL",
            args![
                id.as_bytes().as_slice(),
                i64::from(attempts),
                next_attempt_at
            ],
        )?;
        Ok(changed == 1)
    }

    fn drop_event(&mut self, id: &EventId) -> Result<bool> {
        let changed = self.execute(
            "DELETE FROM event_outbox WHERE event_id = $1 AND delivered_at IS NULL",
            args![id.as_bytes().as_slice()],
        )?;
        Ok(changed == 1)
    }

    fn purge_delivered_events(&mut self, before: i64) -> Result<u64> {
        self.execute(
            "DELETE FROM event_outbox WHERE delivered_at < $1",
            args![before],
        )
    }

    fn undelivered_events(&self) -> Result<u64> {
        self.query_one(
            "SELECT COUNT(*) FROM event_outbox WHERE delivered_at IS NULL AND webhook_id IS NULL",
            args![],
        )?
        .unsigned(0)
    }

    fn event_mark(&self, subject: &str) -> Result<Option<u32>> {
        self.query_opt(
            "SELECT level FROM event_marks WHERE subject = $1",
            args![subject],
        )?
        .map(|row| row.small(0))
        .transpose()
    }

    fn set_event_mark(
        &mut self,
        subject: &str,
        tenant: &TenantId,
        level: u32,
        until: i64,
    ) -> Result<()> {
        self.execute(
            "INSERT INTO event_marks (subject, tenant_id, level, until) VALUES ($1, $2, $3, $4)
             ON CONFLICT (subject) DO UPDATE SET level = excluded.level, until = excluded.until",
            args![
                subject,
                tenant.as_bytes().as_slice(),
                i64::from(level),
                until
            ],
        )?;
        Ok(())
    }

    fn clear_event_mark(&mut self, subject: &str) -> Result<bool> {
        let changed = self.execute("DELETE FROM event_marks WHERE subject = $1", args![subject])?;
        Ok(changed == 1)
    }

    fn purge_event_marks(&mut self, before: i64) -> Result<u64> {
        self.execute("DELETE FROM event_marks WHERE until < $1", args![before])
    }

    fn expiring_tokens(&self, now: i64, until: i64, limit: usize) -> Result<Vec<ExpiringToken>> {
        self.query(
            "SELECT credential_id, tenant_id, principal_id, created_at, expires_at FROM tokens
             WHERE revoked_at IS NULL AND expires_at > $1 AND expires_at <= $2
             ORDER BY expires_at, credential_id LIMIT $3",
            args![now, until, limit_of(limit)],
        )?
        .iter()
        .map(|row| {
            Ok(ExpiringToken {
                id: CredentialId::from_bytes(row.blob(0)?),
                tenant: TenantId::from_bytes(row.blob(1)?),
                principal: PrincipalId::from_bytes(row.blob(2)?),
                created_at: row.int(3)?,
                expires_at: row.int(4)?,
            })
        })
        .collect()
    }
}
