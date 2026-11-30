//! Owner vault rows.

use super::{PgTx, RowExt, args, int};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::vault::OwnerVault;
use oxabl_cache_core::ids::{CacheId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::VaultsTx;

impl VaultsTx for PgTx<'_> {
    fn vault(&self, cache: &CacheId, principal: &PrincipalId) -> Result<Option<OwnerVault>> {
        self.query_opt(
            "SELECT blob, version, updated_at FROM owner_vaults
             WHERE cache_id = $1 AND principal_id = $2",
            args![cache.as_bytes().as_slice(), principal.as_bytes().as_slice()],
        )?
        .map(|row| {
            Ok(OwnerVault {
                blob: row.bytes(0)?,
                version: row.unsigned(1)?,
                updated_at: row.int(2)?,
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
        let changed = self.execute(
            "INSERT INTO owner_vaults (cache_id, principal_id, tenant_id, blob, version, updated_at)
             VALUES ($1, $2, $3, $4, 1, $5)
             ON CONFLICT (cache_id, principal_id) DO NOTHING",
            args![
                cache.as_bytes().as_slice(),
                principal.as_bytes().as_slice(),
                tenant.as_bytes().as_slice(),
                blob,
                now,
            ],
        )?;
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
        let changed = self.execute(
            "UPDATE owner_vaults SET blob = $1, version = version + 1, updated_at = $2
             WHERE cache_id = $3 AND principal_id = $4 AND version = $5",
            args![
                blob,
                now,
                cache.as_bytes().as_slice(),
                principal.as_bytes().as_slice(),
                int(current),
            ],
        )?;
        Ok(changed == 1)
    }

    fn delete_vault(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<bool> {
        let changed = self.execute(
            "DELETE FROM owner_vaults WHERE cache_id = $1 AND principal_id = $2",
            args![cache.as_bytes().as_slice(), principal.as_bytes().as_slice()],
        )?;
        Ok(changed == 1)
    }
}
