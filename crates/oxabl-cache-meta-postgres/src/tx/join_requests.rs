//! Requests to join a cache's roster.

use super::{PgTx, RowExt, args, int};
use oxabl_cache_core::domain::join::{JoinRequest, JoinState};
use oxabl_cache_core::ids::{CacheId, JoinRequestId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::JoinRequestsTx;
use oxabl_cache_core::{Error, Result};
use tokio_postgres::Row;

const COLUMNS: &str = "request_id, tenant_id, cache_id, principal_id, label, descriptor, \
                       id_token, created_at, state, decided_at";

fn request_of(row: &Row) -> Result<JoinRequest> {
    Ok(JoinRequest {
        id: JoinRequestId::from_bytes(row.blob(0)?),
        tenant: TenantId::from_bytes(row.blob(1)?),
        cache: CacheId::from_bytes(row.blob(2)?),
        principal: PrincipalId::from_bytes(row.blob(3)?),
        label: row.text(4)?,
        descriptor: row.text(5)?,
        id_token: row.text(6)?,
        created_at: row.int(7)?,
        state: JoinState::from_code(row.int(8)?)
            .ok_or_else(|| Error::internal("stored join state is unknown"))?,
        decided_at: row.opt_int(9)?,
    })
}

impl JoinRequestsTx for PgTx<'_> {
    fn insert_join_request(&mut self, request: &JoinRequest) -> Result<bool> {
        let changed = self.execute(
            &format!(
                "INSERT INTO join_requests ({COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                 ON CONFLICT (request_id) DO NOTHING"
            ),
            args![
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
            ],
        )?;
        Ok(changed == 1)
    }

    fn join_requests_of(
        &self,
        cache: &CacheId,
        state: JoinState,
        since: i64,
        limit: usize,
    ) -> Result<Vec<JoinRequest>> {
        self.query(
            &format!(
                "SELECT {COLUMNS} FROM join_requests
                 WHERE cache_id = $1 AND state = $2 AND created_at >= $3
                 ORDER BY created_at, request_id LIMIT $4"
            ),
            args![
                cache.as_bytes().as_slice(),
                state.code(),
                since,
                int(limit as u64)
            ],
        )?
        .iter()
        .map(request_of)
        .collect()
    }

    fn join_request(&self, cache: &CacheId, id: &JoinRequestId) -> Result<Option<JoinRequest>> {
        self.query_opt(
            &format!("SELECT {COLUMNS} FROM join_requests WHERE cache_id = $1 AND request_id = $2"),
            args![cache.as_bytes().as_slice(), id.as_bytes().as_slice()],
        )?
        .map(|row| request_of(&row))
        .transpose()
    }

    fn decide_join_request(
        &mut self,
        cache: &CacheId,
        id: &JoinRequestId,
        state: JoinState,
        now: i64,
    ) -> Result<bool> {
        let changed = self.execute(
            "UPDATE join_requests SET state = $1, decided_at = $2
             WHERE cache_id = $3 AND request_id = $4 AND state = 0",
            args![
                state.code(),
                now,
                cache.as_bytes().as_slice(),
                id.as_bytes().as_slice()
            ],
        )?;
        Ok(changed == 1)
    }

    fn withdraw_join_requests(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<u64> {
        self.execute(
            "DELETE FROM join_requests WHERE cache_id = $1 AND principal_id = $2 AND state = 0",
            args![cache.as_bytes().as_slice(), principal.as_bytes().as_slice()],
        )
    }

    fn pending_join_requests(&self, cache: &CacheId, since: i64) -> Result<u64> {
        let row = self.query_one(
            "SELECT COUNT(*) FROM join_requests
             WHERE cache_id = $1 AND state = 0 AND created_at >= $2",
            args![cache.as_bytes().as_slice(), since],
        )?;
        u64::try_from(row.int(0)?).map_err(|_| Error::internal("a negative count"))
    }
}
