//! Requests to join a cache's roster.

use super::SqliteTx;
use crate::db::{DbResult, RowExt, int};
use oxabl_cache_core::domain::join::{JoinRequest, JoinState};
use oxabl_cache_core::ids::{CacheId, JoinRequestId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::JoinRequestsTx;
use oxabl_cache_core::{Error, Result};
use rusqlite::{OptionalExtension, params};

const COLUMNS: &str = "request_id, tenant_id, cache_id, principal_id, label, descriptor, \
                       id_token, created_at, state, decided_at";

fn request_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<(JoinRequest, i64)> {
    Ok((
        JoinRequest {
            id: JoinRequestId::from_bytes(row.blob(0)?),
            tenant: TenantId::from_bytes(row.blob(1)?),
            cache: CacheId::from_bytes(row.blob(2)?),
            principal: PrincipalId::from_bytes(row.blob(3)?),
            label: row.get(4)?,
            descriptor: row.get(5)?,
            id_token: row.get(6)?,
            created_at: row.get(7)?,
            state: JoinState::Pending,
            decided_at: row.get(9)?,
        },
        row.get(8)?,
    ))
}

fn with_state((mut request, code): (JoinRequest, i64)) -> Result<JoinRequest> {
    request.state = JoinState::from_code(code)
        .ok_or_else(|| Error::internal("stored join state is unknown"))?;
    Ok(request)
}

impl JoinRequestsTx for SqliteTx<'_> {
    fn insert_join_request(&mut self, request: &JoinRequest) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(&format!(
                "INSERT INTO join_requests ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT (request_id) DO NOTHING"
            ))
            .db()?
            .execute(params![
                request.id.as_bytes().as_slice(),
                request.tenant.as_bytes().as_slice(),
                request.cache.as_bytes().as_slice(),
                request.principal.as_bytes().as_slice(),
                request.label,
                request.descriptor,
                request.id_token,
                request.created_at,
                request.state.code(),
                request.decided_at,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn join_requests_of(
        &self,
        cache: &CacheId,
        state: JoinState,
        since: i64,
        limit: usize,
    ) -> Result<Vec<JoinRequest>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM join_requests
                 WHERE cache_id = ?1 AND state = ?2 AND created_at >= ?3
                 ORDER BY created_at, request_id LIMIT ?4"
            ))
            .db()?;
        let rows: Vec<(JoinRequest, i64)> = statement
            .query_map(
                params![
                    cache.as_bytes().as_slice(),
                    state.code(),
                    since,
                    int(limit as u64)
                ],
                request_of,
            )
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()?;
        rows.into_iter().map(with_state).collect()
    }

    fn join_request(&self, cache: &CacheId, id: &JoinRequestId) -> Result<Option<JoinRequest>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM join_requests WHERE cache_id = ?1 AND request_id = ?2"
            ))
            .db()?
            .query_row(
                params![cache.as_bytes().as_slice(), id.as_bytes().as_slice()],
                request_of,
            )
            .optional()
            .db()?
            .map(with_state)
            .transpose()
    }

    fn decide_join_request(
        &mut self,
        cache: &CacheId,
        id: &JoinRequestId,
        state: JoinState,
        now: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .execute(
                "UPDATE join_requests SET state = ?1, decided_at = ?2
                 WHERE cache_id = ?3 AND request_id = ?4 AND state = 0",
                params![
                    state.code(),
                    now,
                    cache.as_bytes().as_slice(),
                    id.as_bytes().as_slice()
                ],
            )
            .db()?;
        Ok(changed == 1)
    }

    fn withdraw_join_requests(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<u64> {
        let changed = self
            .conn
            .execute(
                "DELETE FROM join_requests WHERE cache_id = ?1 AND principal_id = ?2 AND state = 0",
                params![cache.as_bytes().as_slice(), principal.as_bytes().as_slice()],
            )
            .db()?;
        Ok(changed as u64)
    }

    fn pending_join_requests(&self, cache: &CacheId, since: i64) -> Result<u64> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM join_requests
                 WHERE cache_id = ?1 AND state = 0 AND created_at >= ?2",
                params![cache.as_bytes().as_slice(), since],
                |row| row.get(0),
            )
            .db()?;
        u64::try_from(count).map_err(|_| Error::internal("a negative count"))
    }
}
