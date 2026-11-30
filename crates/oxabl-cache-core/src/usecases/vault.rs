//! Owner vaults: a principal's sealed key file for a cache, stored opaquely. A principal
//! reaches only its own vault, whatever its scopes.

use crate::domain::principal::Caller;
use crate::domain::scope::Scope;
use crate::domain::vault::{AGE_HEADER, MAX_VAULT_BYTES, OwnerVault};
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::CacheId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::scoped_cache::scoped_cache;

fn check_blob(blob: &[u8]) -> Result<()> {
    if blob.is_empty() || blob.len() > MAX_VAULT_BYTES {
        return Err(Error::bad_request(format!(
            "a vault is 1 to {MAX_VAULT_BYTES} bytes"
        )));
    }
    if !blob.starts_with(AGE_HEADER) {
        return Err(Error::bad_request("a vault is an age file"));
    }
    Ok(())
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// The caller's own vault for the cache. Needs `cache:admin`. `NotFound` when there is none.
    pub async fn get_vault(&self, caller: &Caller, cache: CacheId) -> Result<OwnerVault> {
        let caller = caller.clone();
        self.meta
            .read(move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                tx.vault(&cache, &caller.principal)?.ok_or(Error::NotFound)
            })
            .await
    }

    /// Stores the caller's own vault for the cache, only when `version` is one above the
    /// stored version (1 when there is none); otherwise a conflict that names the stored
    /// version. The blob is an age file of at most [`MAX_VAULT_BYTES`]. Needs `cache:admin`.
    /// Returns the storing time.
    pub async fn put_vault(
        &self,
        caller: &Caller,
        cache: CacheId,
        version: u64,
        blob: Vec<u8>,
    ) -> Result<i64> {
        check_blob(&blob)?;
        let (caller, now) = (caller.clone(), self.now());
        self.meta
            .transact_in(TxScope::Cache(cache), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                let principal = caller.principal;
                let current = tx
                    .vault(&cache, &principal)?
                    .map_or(0, |vault| vault.version);
                let stale = || Error::Conflict(Conflict::VaultVersion { current });
                if current.checked_add(1) != Some(version) {
                    return Err(stale());
                }
                let stored = if current == 0 {
                    tx.insert_vault(&caller.tenant, &cache, &principal, &blob, now)?
                } else {
                    tx.update_vault(&cache, &principal, current, &blob, now)?
                };
                if stored { Ok(now) } else { Err(stale()) }
            })
            .await
    }

    /// Removes the caller's own vault for the cache. `NotFound` when there is none. Needs
    /// `cache:admin`.
    pub async fn delete_vault(&self, caller: &Caller, cache: CacheId) -> Result<()> {
        let caller = caller.clone();
        self.meta
            .transact_in(TxScope::Cache(cache), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                if tx.delete_vault(&cache, &caller.principal)? {
                    Ok(())
                } else {
                    Err(Error::NotFound)
                }
            })
            .await
    }
}
