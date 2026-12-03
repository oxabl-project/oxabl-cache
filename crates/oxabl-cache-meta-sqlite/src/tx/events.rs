//! The outbox of the event sink and the threshold marks.

use super::SqliteTx;
use crate::db::{DbResult, RowExt, corrupt};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::event::{Event, EventKind, ExpiringToken, PendingEvent};
use oxabl_cache_core::ids::{CredentialId, EventId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::EventsTx;
use rusqlite::{OptionalExtension, params};

fn pending_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<PendingEvent> {
    let kind: String = row.get(1)?;
    Ok(PendingEvent {
        event: Event {
            id: EventId::from_bytes(row.blob(0)?),
            kind: EventKind::parse(&kind).ok_or_else(|| corrupt(1, "event kind"))?,
            tenant: TenantId::from_bytes(row.blob(2)?),
            data: row.get(3)?,
            dedup_key: row.get(4)?,
            created_at: row.get(5)?,
        },
        attempts: row.small(6)?,
    })
}

impl EventsTx for SqliteTx<'_> {
    fn insert_event(&mut self, event: &Event) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO event_outbox (event_id, kind, tenant_id, data, dedup_key, created_at,
                     attempts, next_attempt_at, delivered_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?6, NULL)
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
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn due_events(&self, now: i64, limit: usize) -> Result<Vec<PendingEvent>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT event_id, kind, tenant_id, data, dedup_key, created_at, attempts
                 FROM event_outbox
                 WHERE delivered_at IS NULL AND webhook_id IS NULL AND next_attempt_at <= ?1
                 ORDER BY created_at, event_id LIMIT ?2",
            )
            .db()?;
        statement
            .query_map(
                params![now, i64::try_from(limit).unwrap_or(i64::MAX)],
                pending_of,
            )
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }

    fn mark_events_delivered(&mut self, ids: &[EventId], now: i64) -> Result<u64> {
        let mut statement = self
            .conn
            .prepare_cached(
                "UPDATE event_outbox SET delivered_at = ?2
                 WHERE event_id = ?1 AND delivered_at IS NULL",
            )
            .db()?;
        let mut marked = 0;
        for id in ids {
            marked += statement
                .execute(params![id.as_bytes().as_slice(), now])
                .db()? as u64;
        }
        Ok(marked)
    }

    fn defer_event(&mut self, id: &EventId, attempts: u32, next_attempt_at: i64) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE event_outbox SET attempts = ?2, next_attempt_at = ?3
                 WHERE event_id = ?1 AND delivered_at IS NULL",
            )
            .db()?
            .execute(params![id.as_bytes().as_slice(), attempts, next_attempt_at])
            .db()?;
        Ok(changed == 1)
    }

    fn drop_event(&mut self, id: &EventId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM event_outbox WHERE event_id = ?1 AND delivered_at IS NULL")
            .db()?
            .execute(params![id.as_bytes().as_slice()])
            .db()?;
        Ok(changed == 1)
    }

    fn purge_delivered_events(&mut self, before: i64) -> Result<u64> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM event_outbox WHERE delivered_at < ?1")
            .db()?
            .execute(params![before])
            .db()?;
        Ok(changed as u64)
    }

    fn undelivered_events(&self) -> Result<u64> {
        self.conn
            .prepare_cached(
                "SELECT COUNT(*) FROM event_outbox WHERE delivered_at IS NULL AND webhook_id IS NULL",
            )
            .db()?
            .query_row([], |row| row.unsigned(0))
            .db()
    }

    fn event_mark(&self, subject: &str) -> Result<Option<u32>> {
        self.conn
            .prepare_cached("SELECT level FROM event_marks WHERE subject = ?1")
            .db()?
            .query_row(params![subject], |row| row.small(0))
            .optional()
            .db()
    }

    fn set_event_mark(
        &mut self,
        subject: &str,
        tenant: &TenantId,
        level: u32,
        until: i64,
    ) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO event_marks (subject, tenant_id, level, until) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (subject) DO UPDATE SET level = excluded.level, until = excluded.until",
            )
            .db()?
            .execute(params![subject, tenant.as_bytes().as_slice(), level, until])
            .db()?;
        Ok(())
    }

    fn clear_event_mark(&mut self, subject: &str) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM event_marks WHERE subject = ?1")
            .db()?
            .execute(params![subject])
            .db()?;
        Ok(changed == 1)
    }

    fn purge_event_marks(&mut self, before: i64) -> Result<u64> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM event_marks WHERE until < ?1")
            .db()?
            .execute(params![before])
            .db()?;
        Ok(changed as u64)
    }

    fn expiring_tokens(&self, now: i64, until: i64, limit: usize) -> Result<Vec<ExpiringToken>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT credential_id, tenant_id, principal_id, created_at, expires_at FROM tokens
                 WHERE revoked_at IS NULL AND expires_at > ?1 AND expires_at <= ?2
                 ORDER BY expires_at, credential_id LIMIT ?3",
            )
            .db()?;
        statement
            .query_map(
                params![now, until, i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| {
                    Ok(ExpiringToken {
                        id: CredentialId::from_bytes(row.blob(0)?),
                        tenant: TenantId::from_bytes(row.blob(1)?),
                        principal: PrincipalId::from_bytes(row.blob(2)?),
                        created_at: row.get(3)?,
                        expires_at: row.get(4)?,
                    })
                },
            )
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }
}
