//! Accepted audiences, their releases and used proof tokens.

use super::SqliteTx;
use crate::db::{DbResult, RowExt};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::oidc::AudiencePair;
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::ports::metadata::{AudienceRelease, AudiencesTx};
use rusqlite::{OptionalExtension, params};

impl AudiencesTx for SqliteTx<'_> {
    fn audience_holder(&self, pair: &AudiencePair) -> Result<Option<TenantId>> {
        self.conn
            .prepare_cached(
                "SELECT tenant_id FROM oidc_audiences WHERE issuer = ?1 AND audience = ?2",
            )
            .db()?
            .query_row(params![pair.issuer, pair.audience], |row| {
                Ok(TenantId::from_bytes(row.blob(0)?))
            })
            .optional()
            .db()
    }

    fn audience_release(&self, pair: &AudiencePair) -> Result<Option<AudienceRelease>> {
        self.conn
            .prepare_cached(
                "SELECT released_by, released_at FROM audience_releases
                 WHERE issuer = ?1 AND audience = ?2",
            )
            .db()?
            .query_row(params![pair.issuer, pair.audience], |row| {
                Ok(AudienceRelease {
                    released_by: row.opt_blob(0)?.map(TenantId::from_bytes),
                    released_at: row.get(1)?,
                })
            })
            .optional()
            .db()
    }

    fn insert_audience(&mut self, tenant: &TenantId, pair: &AudiencePair) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO NOTHING",
            )
            .db()?
            .execute(params![
                tenant.as_bytes().as_slice(),
                pair.issuer,
                pair.audience
            ])
            .db()?;
        if changed != 1 {
            return Ok(false);
        }
        self.conn
            .prepare_cached("DELETE FROM audience_releases WHERE issuer = ?1 AND audience = ?2")
            .db()?
            .execute(params![pair.issuer, pair.audience])
            .db()?;
        Ok(true)
    }

    fn release_audience(
        &mut self,
        tenant: &TenantId,
        pair: &AudiencePair,
        released_by: Option<&TenantId>,
        now: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "DELETE FROM oidc_audiences WHERE tenant_id = ?1 AND issuer = ?2 AND audience = ?3",
            )
            .db()?
            .execute(params![
                tenant.as_bytes().as_slice(),
                pair.issuer,
                pair.audience
            ])
            .db()?;
        if changed != 1 {
            return Ok(false);
        }
        self.conn
            .prepare_cached(
                "INSERT INTO audience_releases (issuer, audience, released_by, released_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (issuer, audience) DO UPDATE
                 SET released_by = excluded.released_by, released_at = excluded.released_at",
            )
            .db()?
            .execute(params![
                pair.issuer,
                pair.audience,
                released_by.map(|tenant| tenant.as_bytes().to_vec()),
                now
            ])
            .db()?;
        Ok(true)
    }

    fn purge_audience_releases(&mut self, before: i64) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM audience_releases WHERE released_at < ?1")
            .db()?
            .execute([before])
            .db()?;
        Ok(())
    }

    fn forget_audience_release(&mut self, pair: &AudiencePair) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM audience_releases WHERE issuer = ?1 AND audience = ?2")
            .db()?
            .execute(params![pair.issuer, pair.audience])
            .db()?;
        Ok(())
    }

    fn consume_id_token(
        &mut self,
        tenant: &TenantId,
        issuer: &str,
        token_id: &str,
        expires_at: i64,
        now: i64,
    ) -> Result<bool> {
        self.conn
            .prepare_cached("DELETE FROM consumed_id_tokens WHERE expires_at < ?1")
            .db()?
            .execute([now])
            .db()?;
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO consumed_id_tokens (issuer, token_id, expires_at, tenant_id)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (issuer, token_id) DO NOTHING",
            )
            .db()?
            .execute(params![
                issuer,
                token_id,
                expires_at,
                tenant.as_bytes().as_slice()
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn id_token_tenant(&self, issuer: &str, token_id: &str) -> Result<Option<TenantId>> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT tenant_id FROM consumed_id_tokens WHERE issuer = ?1 AND token_id = ?2",
            )
            .db()?
            .query_row(params![issuer, token_id], |row| row.opt_blob(0))
            .optional()
            .db()?;
        Ok(found.flatten().map(TenantId::from_bytes))
    }
}
