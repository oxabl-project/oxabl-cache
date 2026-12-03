//! Accepted audiences, their releases and used proof tokens.

use super::{PgTx, RowExt, args};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::oidc::AudiencePair;
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::ports::metadata::{AudienceRelease, AudiencesTx};

impl AudiencesTx for PgTx<'_> {
    fn audience_holder(&self, pair: &AudiencePair) -> Result<Option<TenantId>> {
        self.query_opt(
            "SELECT tenant_id FROM oidc_audiences WHERE issuer = $1 AND audience = $2",
            args![pair.issuer, pair.audience],
        )?
        .map(|row| Ok(TenantId::from_bytes(row.blob(0)?)))
        .transpose()
    }

    fn audience_release(&self, pair: &AudiencePair) -> Result<Option<AudienceRelease>> {
        self.query_opt(
            "SELECT released_by, released_at FROM audience_releases
             WHERE issuer = $1 AND audience = $2",
            args![pair.issuer, pair.audience],
        )?
        .map(|row| {
            Ok(AudienceRelease {
                released_by: row.opt_blob(0)?.map(TenantId::from_bytes),
                released_at: row.int(1)?,
            })
        })
        .transpose()
    }

    fn insert_audience(&mut self, tenant: &TenantId, pair: &AudiencePair) -> Result<bool> {
        let changed = self.execute(
            "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
            args![tenant.as_bytes().as_slice(), pair.issuer, pair.audience],
        )?;
        if changed != 1 {
            return Ok(false);
        }
        self.execute(
            "DELETE FROM audience_releases WHERE issuer = $1 AND audience = $2",
            args![pair.issuer, pair.audience],
        )?;
        Ok(true)
    }

    fn release_audience(
        &mut self,
        tenant: &TenantId,
        pair: &AudiencePair,
        released_by: Option<&TenantId>,
        now: i64,
    ) -> Result<bool> {
        let changed = self.execute(
            "DELETE FROM oidc_audiences WHERE tenant_id = $1 AND issuer = $2 AND audience = $3",
            args![tenant.as_bytes().as_slice(), pair.issuer, pair.audience],
        )?;
        if changed != 1 {
            return Ok(false);
        }
        let released_by = released_by.map(|tenant| tenant.as_bytes().to_vec());
        self.execute(
            "INSERT INTO audience_releases (issuer, audience, released_by, released_at)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (issuer, audience) DO UPDATE
             SET released_by = excluded.released_by, released_at = excluded.released_at",
            args![pair.issuer, pair.audience, released_by, now],
        )?;
        Ok(true)
    }

    fn purge_audience_releases(&mut self, before: i64) -> Result<()> {
        self.execute(
            "DELETE FROM audience_releases WHERE released_at < $1",
            args![before],
        )?;
        Ok(())
    }

    fn forget_audience_release(&mut self, pair: &AudiencePair) -> Result<()> {
        self.execute(
            "DELETE FROM audience_releases WHERE issuer = $1 AND audience = $2",
            args![pair.issuer, pair.audience],
        )?;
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
        self.execute(
            "DELETE FROM consumed_id_tokens WHERE expires_at < $1",
            args![now],
        )?;
        let changed = self.execute(
            "INSERT INTO consumed_id_tokens (issuer, token_id, expires_at, tenant_id)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (issuer, token_id) DO NOTHING",
            args![issuer, token_id, expires_at, tenant.as_bytes().as_slice()],
        )?;
        Ok(changed == 1)
    }

    fn id_token_tenant(&self, issuer: &str, token_id: &str) -> Result<Option<TenantId>> {
        let found = self.query_opt(
            "SELECT tenant_id FROM consumed_id_tokens WHERE issuer = $1 AND token_id = $2",
            args![issuer, token_id],
        )?;
        Ok(found
            .map(|row| row.opt_blob(0))
            .transpose()?
            .flatten()
            .map(TenantId::from_bytes))
    }
}
