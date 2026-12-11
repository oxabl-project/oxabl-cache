//! A tenant administrator's own limit for one cache.

use crate::domain::cache::Cache;
use crate::domain::principal::Caller;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::CacheId;
use crate::ports::TxScope;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler};
use crate::usecases::cache_create::check_own_hard_bytes;

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Sets a cache's own hard quota, or with `None` clears it so the cache follows its
    /// tenant's. Needs `tenant:admin`. A limit of 0, which would refuse every write, or
    /// one above the tenant's hard quota is `BadRequest`. Returns the cache as stored and
    /// the limit now in force.
    pub async fn set_cache_hard_bytes(
        &self,
        caller: &Caller,
        cache: CacheId,
        own_hard_bytes: Option<u64>,
    ) -> Result<(Cache, u64)> {
        caller.require_tenant_admin()?;
        if own_hard_bytes == Some(0) {
            return Err(Error::bad_request(
                "hard_bytes must be more than 0, or null to follow the tenant's quota",
            ));
        }
        let tenant = caller.tenant;
        let default_hard_bytes = self.config.default_hard_bytes;
        self.meta
            .transact_in(TxScope::TenantCache(tenant, cache), move |tx| {
                let mut stored = tx.cache(&tenant, &cache)?.ok_or(Error::NotFound)?;
                let tenant_hard_bytes = tx.tenant(&tenant)?.ok_or(Error::NotFound)?.hard_bytes;
                check_own_hard_bytes(own_hard_bytes, tenant_hard_bytes)?;
                stored.own_hard_bytes = own_hard_bytes;
                let in_force = stored.hard_bytes(tenant_hard_bytes, default_hard_bytes);
                if !tx.set_cache_hard_bytes(&tenant, &cache, own_hard_bytes, in_force)? {
                    return Err(Error::NotFound);
                }
                Ok((stored, in_force))
            })
            .await
    }
}
