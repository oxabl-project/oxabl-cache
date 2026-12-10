//! Quota eviction on live bytes: personal entries first, oldest access day first.

use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::TenantId;
use crate::ports::TxScope;
use crate::ports::metadata::EvictionScope;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler};
use crate::usecases::entry_removal::remove_entries;
use std::collections::HashMap;

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// For each cache above the high watermark of its hard quota (resolved against its
    /// tenant's), deletes entries
    /// until live bytes are at or below the low watermark. Returns the entries deleted.
    pub async fn gc_eviction(&self) -> Result<u64> {
        let (caches, tenants) = self
            .meta
            .read(|tx| Ok((tx.all_caches()?, tx.all_tenants()?)))
            .await?;
        let tenant_hard_bytes: HashMap<TenantId, Option<u64>> = tenants
            .into_iter()
            .map(|tenant| (tenant.id, tenant.hard_bytes))
            .collect();
        let (high, low) = (
            self.config.evict_high_permille,
            self.config.evict_low_permille,
        );
        let batch = self.config.gc_batch;
        let mut total = 0;
        for cache in caches {
            let hard_bytes = cache.hard_bytes(
                tenant_hard_bytes.get(&cache.tenant).copied().flatten(),
                self.config.default_hard_bytes,
            );
            if cache.live_bytes.saturating_mul(1000) <= hard_bytes.saturating_mul(high) {
                continue;
            }
            let target = hard_bytes / 1000 * low;
            let (tenant, id) = (cache.tenant, cache.id);
            for scope in [EvictionScope::Personal, EvictionScope::Trusted] {
                loop {
                    let now = self.now();
                    let removed = self
                        .gc_transact_in(TxScope::Cache(id), move |tx| {
                            let current = tx.cache(&tenant, &id)?.ok_or(Error::NotFound)?;
                            if current.live_bytes <= target {
                                return Ok(0);
                            }
                            let excess = current.live_bytes - target;
                            let oldest = tx.oldest_entries(&id, scope, batch)?;
                            let removal =
                                remove_entries(tx, &id, &oldest, now, |freed| freed >= excess)?;
                            Ok(removal.entries)
                        })
                        .await?;
                    if removed == 0 {
                        break;
                    }
                    total += removed;
                }
            }
        }
        Ok(total)
    }
}
