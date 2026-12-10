//! Caches and their quotas.

use crate::ids::{CacheId, TenantId};

/// One cache per codebase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    /// The cache id.
    pub id: CacheId,
    /// The owning tenant.
    pub tenant: TenantId,
    /// Customer-chosen name.
    pub display_name: String,
    /// Days an entry may go unread before retention deletes it.
    pub retention_days: u32,
    /// The cache's own hard limit on live plus pending bytes; `None` follows the tenant's
    /// (see [`Cache::hard_bytes`]).
    pub own_hard_bytes: Option<u64>,
    /// Generation of the cache root key, from the current roster.
    pub epoch: u32,
    /// Version of the current roster, 0 before the first.
    pub roster_version: u64,
    /// Sum of the lengths of live segments.
    pub live_bytes: u64,
    /// Sum of the sizes of pending packs.
    pub pending_bytes: u64,
    /// Creation time, unix seconds.
    pub created_at: i64,
}

impl Cache {
    /// The hard limit of this cache, resolved at every check: its own limit; without one,
    /// the tenant's hard quota, or `default_hard_bytes` for a tenant with none. A tenant
    /// quota lowered below an own limit leaves it: the tenant's quota bounds admission apart.
    pub fn hard_bytes(&self, tenant_hard_bytes: Option<u64>, default_hard_bytes: u64) -> u64 {
        self.own_hard_bytes
            .or(tenant_hard_bytes)
            .unwrap_or(default_hard_bytes)
    }
}

/// Byte accounting of one cache, as reported to its readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheQuota {
    /// The cache's hard limit, from [`Cache::hard_bytes`].
    pub hard_bytes: u64,
    /// The cache's own limit; `None` while it follows its tenant's.
    pub own_hard_bytes: Option<u64>,
    /// Bytes entries still name; drives eviction and admission.
    pub live_bytes: u64,
    /// Bytes of packs awaiting commit.
    pub pending_bytes: u64,
    /// Bytes occupying storage: pending, live and in grace.
    pub stored_bytes: u64,
    /// Stored bytes that compaction and the sweep will free.
    pub reclaimable_bytes: u64,
}
