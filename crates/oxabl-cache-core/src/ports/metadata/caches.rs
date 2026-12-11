//! Caches.

use crate::domain::cache::Cache;
use crate::error::Result;
use crate::ids::{CacheId, TenantId};

/// Cache rows and byte counters.
pub trait CachesTx {
    /// Inserts a cache; `false` if the id exists. `hard_bytes` is the limit in force now,
    /// kept for the nodes of the previous release during a rollout.
    fn insert_cache(&mut self, cache: &Cache, hard_bytes: u64) -> Result<bool>;
    /// A cache of the tenant; another tenant's cache is `None`.
    fn cache(&self, tenant: &TenantId, id: &CacheId) -> Result<Option<Cache>>;
    /// The tenant that owns a cache.
    fn cache_tenant(&self, id: &CacheId) -> Result<Option<TenantId>>;
    /// Sets or clears a cache's own hard quota, with the limit then in force as
    /// [`CachesTx::insert_cache`] keeps it; `false` if the tenant holds no such cache.
    fn set_cache_hard_bytes(
        &mut self,
        tenant: &TenantId,
        id: &CacheId,
        own_hard_bytes: Option<u64>,
        hard_bytes: u64,
    ) -> Result<bool>;
    /// Every cache of every tenant.
    fn all_caches(&self) -> Result<Vec<Cache>>;
    /// Adds signed deltas to a cache's live and pending byte counters; a counter
    /// that would go negative is an internal error.
    fn adjust_cache_bytes(&mut self, cache: &CacheId, live: i64, pending: i64) -> Result<()>;
}
