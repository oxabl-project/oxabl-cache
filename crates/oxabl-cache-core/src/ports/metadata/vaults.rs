//! Owner vault rows.

use crate::domain::vault::OwnerVault;
use crate::error::Result;
use crate::ids::{CacheId, PrincipalId, TenantId};

/// One opaque vault per cache and principal.
pub trait VaultsTx {
    /// The principal's vault for the cache.
    fn vault(&self, cache: &CacheId, principal: &PrincipalId) -> Result<Option<OwnerVault>>;
    /// Stores version 1; `false` if the principal already has a vault for the cache.
    fn insert_vault(
        &mut self,
        tenant: &TenantId,
        cache: &CacheId,
        principal: &PrincipalId,
        blob: &[u8],
        now: i64,
    ) -> Result<bool>;
    /// Replaces the vault with `version` one above `current`; `false` if the stored version
    /// is not `current`.
    fn update_vault(
        &mut self,
        cache: &CacheId,
        principal: &PrincipalId,
        current: u64,
        blob: &[u8],
        now: i64,
    ) -> Result<bool>;
    /// Removes the vault; `false` if there was none.
    fn delete_vault(&mut self, cache: &CacheId, principal: &PrincipalId) -> Result<bool>;
}
