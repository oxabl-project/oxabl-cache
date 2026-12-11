//! Creating caches and registering their owner keys.

use crate::domain::cache::Cache;
use crate::domain::principal::Caller;
use crate::domain::roster::PublicKey;
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::CacheId;
use crate::ports::TxScope;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler};

/// What a new cache is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheSpec {
    /// Customer-chosen name.
    pub display_name: String,
    /// Retention in days; the configured default when `None`.
    pub retention_days: Option<u32>,
    /// The cache's own hard quota in bytes; `None` follows the tenant's.
    pub hard_bytes: Option<u64>,
    /// At least one owner key; the server checks roster signatures against these.
    pub owner_keys: Vec<PublicKey>,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Creates a cache in the caller's tenant. Needs `tenant:admin`. A display name
    /// is unique within the tenant: a second cache of that name is `Conflict(Exists)`.
    /// A cache's own hard quota is more than 0 and at most its tenant's: otherwise
    /// `BadRequest`. A tenant holds at most
    /// [`max_caches_per_tenant`](crate::Config::max_caches_per_tenant) caches; one more is
    /// `QuotaExceeded`.
    pub async fn create_cache(&self, caller: &Caller, spec: CacheSpec) -> Result<CacheId> {
        caller.require_tenant_admin()?;
        if spec.owner_keys.is_empty() || spec.display_name.is_empty() {
            return Err(Error::bad_request("a cache needs a name and an owner key"));
        }
        check_own_nonzero(spec.hard_bytes)?;
        let cache = Cache {
            id: CacheId::random(),
            tenant: caller.tenant,
            display_name: spec.display_name,
            retention_days: spec
                .retention_days
                .unwrap_or(self.config.default_retention_days),
            own_hard_bytes: spec.hard_bytes,
            epoch: 0,
            roster_version: 0,
            live_bytes: 0,
            pending_bytes: 0,
            created_at: self.now(),
        };
        let id = cache.id;
        let keys = spec.owner_keys;
        let most = self.config.max_caches_per_tenant;
        let default_hard_bytes = self.config.default_hard_bytes;
        self.meta
            .transact_in(TxScope::Tenant(cache.tenant), move |tx| {
                if tx.cache_name_taken(&cache.tenant, &cache.display_name)? {
                    return Err(Error::Conflict(Conflict::Exists));
                }
                let tenant = tx.tenant(&cache.tenant)?.ok_or(Error::NotFound)?;
                check_own_hard_bytes(cache.own_hard_bytes, tenant.hard_bytes)?;
                if tx.cache_count(&cache.tenant)? >= u64::from(most) {
                    return Err(Error::QuotaExceeded);
                }
                let in_force = cache.hard_bytes(tenant.hard_bytes, default_hard_bytes);
                if !tx.insert_cache(&cache, in_force)? {
                    return Err(Error::Conflict(Conflict::Exists));
                }
                tx.set_owner_keys(&cache.id, &keys)
            })
            .await?;
        Ok(id)
    }

    /// Replaces the owner keys of a cache. Needs `tenant:admin`.
    pub async fn set_owner_keys(
        &self,
        caller: &Caller,
        cache: CacheId,
        keys: Vec<PublicKey>,
    ) -> Result<()> {
        caller.require_tenant_admin()?;
        if keys.is_empty() {
            return Err(Error::bad_request("a cache needs an owner key"));
        }
        let tenant = caller.tenant;
        self.meta
            .transact_in(TxScope::TenantCache(tenant, cache), move |tx| {
                tx.cache(&tenant, &cache)?.ok_or(Error::NotFound)?;
                tx.set_owner_keys(&cache, &keys)
            })
            .await
    }
}

/// Refuses a cache's own hard quota of 0, which would refuse every write.
pub(crate) fn check_own_nonzero(own: Option<u64>) -> Result<()> {
    if own == Some(0) {
        return Err(Error::bad_request(
            "hard_bytes must be more than 0, or null to follow the tenant's quota",
        ));
    }
    Ok(())
}

/// Refuses a cache's own hard quota above its tenant's.
pub(crate) fn check_own_hard_bytes(own: Option<u64>, tenant: Option<u64>) -> Result<()> {
    match (own, tenant) {
        (Some(bytes), Some(limit)) if bytes > limit => Err(Error::bad_request(format!(
            "hard_bytes may not exceed the tenant's hard quota of {limit} bytes"
        ))),
        _ => Ok(()),
    }
}
