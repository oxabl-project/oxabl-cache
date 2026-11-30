//! Owner vault rows.

use super::SqliteTx;
use crate::db::{DbResult, int};
use oxabl_cache_core::domain::vault::OwnerVault;
use oxabl_cache_core::ids::{CacheId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::VaultsTx;
use oxabl_cache_core::{Error, Result};
use rusqlite::{OptionalExtension, params};

impl VaultsTx for SqliteTx<'_> {
    fn vault(&self, cache: &CacheId, principal: &PrincipalId) -> Result<Option<OwnerVault>> {
        let row: Option<(Vec<u8>, i64, i64)> = self
            .conn
            .prepare_cached(
                "SELECT blob, version, updated_at FROM owner_vaults
                 WHERE cache_id = ?1 AND principal_id = ?2",
            )
            .db()?
            .query_row(
                params![cache.as_bytes().as_slice(), principal.as_bytes().as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .db()?;
        row.map(|(blob, version, updated_at)| {
            Ok(OwnerVault {
                blob,
                version: u64::try_from(version)
                    .map_err(|_| Error::internal("a negative vault version"))?,
                updated_at,
            })
        })
        .transpose()
    }

    fn insert_vault(
        &mut self,
        tenant: &TenantId,
        cache: &CacheId,
        principal: &PrincipalId,
        blob: &[u8],
        now: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO owner_vaults (cache_id, principal_id, tenant_id, blob, version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)
                 ON CONFLICT (cache_id, principal_id) DO NOTHING",
            )
            .db()?
            .execute(params![
                cache.as_bytes().as_slice(),
                principal.as_bytes().as_slice(),
                tenant.as_bytes().as_slice(),
                blob,
                now,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn update_vault(
        &mut self,
        cache: &CacheId,
        principal: &PrincipalId,
        current: u64,
        blob: &[u8],
        now: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE owner_vaults SET blob = ?1, version = version + 1, updated_at = ?2
                 WHERE cache_id = ?3 AND principal_id = ?4 AND version = ?5",
            )
            .db()?
            .execute(params![
                blob,
                now,
                cache.as_bytes().as_slice(),
                principal.as_bytes().as_slice(),
                int(current),
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn delete_vault(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM owner_vaults WHERE cache_id = ?1 AND principal_id = ?2")
            .db()?
            .execute(params![
                cache.as_bytes().as_slice(),
                principal.as_bytes().as_slice()
            ])
            .db()?;
        Ok(changed == 1)
    }
}
