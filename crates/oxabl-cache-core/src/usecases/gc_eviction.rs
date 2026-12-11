//! Quota eviction on live bytes: personal entries first, oldest access day first.

use crate::domain::cache::Cache;
use crate::domain::entry::EntryRef;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::{CacheId, TenantId};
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
    /// tenant's), deletes entries until live bytes are at or below the low watermark. Then,
    /// for each tenant with a hard quota whose caches together pass the high watermark of
    /// it, deletes entries across those caches, personal first, oldest access day first,
    /// down to the low watermark. Returns the entries deleted.
    pub async fn gc_eviction(&self) -> Result<u64> {
        let (caches, tenants) = self
            .meta
            .read(|tx| Ok((tx.all_caches()?, tx.all_tenants()?)))
            .await?;
        let tenant_hard_bytes: HashMap<TenantId, Option<u64>> = tenants
            .into_iter()
            .map(|tenant| (tenant.id, tenant.hard_bytes))
            .collect();
        let mut total = 0;
        for cache in &caches {
            let hard_bytes = cache.hard_bytes(
                tenant_hard_bytes.get(&cache.tenant).copied().flatten(),
                self.config.default_hard_bytes,
            );
            total += self.evict_cache(cache, hard_bytes).await?;
        }
        let mut by_tenant: HashMap<TenantId, Vec<CacheId>> = HashMap::new();
        for cache in &caches {
            by_tenant.entry(cache.tenant).or_default().push(cache.id);
        }
        for (tenant, hard_bytes) in tenant_hard_bytes {
            let (Some(hard_bytes), Some(ids)) = (hard_bytes, by_tenant.get(&tenant)) else {
                continue;
            };
            total += self.evict_tenant(tenant, ids, hard_bytes).await?;
        }
        Ok(total)
    }

    async fn evict_cache(&self, cache: &Cache, hard_bytes: u64) -> Result<u64> {
        let (high, low) = (
            self.config.evict_high_permille,
            self.config.evict_low_permille,
        );
        if cache.live_bytes.saturating_mul(1000) <= hard_bytes.saturating_mul(high) {
            return Ok(0);
        }
        let target = hard_bytes / 1000 * low;
        let batch = self.config.gc_batch;
        let (tenant, id) = (cache.tenant, cache.id);
        let mut total = 0;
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
        Ok(total)
    }

    /// One round reads the oldest `gc_batch` entries of each cache in the scope, keeps the
    /// oldest `gc_batch` of them all, and removes them oldest first, one transaction for
    /// each run of entries of the same cache, until the tenant is at the target. A scope
    /// ends when a read returns no entries.
    async fn evict_tenant(
        &self,
        tenant: TenantId,
        caches: &[CacheId],
        hard_bytes: u64,
    ) -> Result<u64> {
        let (high, low) = (
            self.config.evict_high_permille,
            self.config.evict_low_permille,
        );
        let (live, _) = self.meta.read(move |tx| tx.tenant_bytes(&tenant)).await?;
        if live.saturating_mul(1000) <= hard_bytes.saturating_mul(high) {
            return Ok(0);
        }
        let target = hard_bytes / 1000 * low;
        let batch = self.config.gc_batch;
        let mut total = 0;
        for scope in [EvictionScope::Personal, EvictionScope::Trusted] {
            loop {
                let ids = caches.to_vec();
                let mut oldest: Vec<(CacheId, EntryRef)> = self
                    .meta
                    .read(move |tx| {
                        let mut all = Vec::new();
                        for id in ids {
                            if tx.cache(&tenant, &id)?.is_none() {
                                continue;
                            }
                            for entry in tx.oldest_entries(&id, scope, batch)? {
                                all.push((id, entry));
                            }
                        }
                        Ok(all)
                    })
                    .await?;
                if oldest.is_empty() {
                    break;
                }
                oldest.sort_by_key(|(_, entry)| (entry.access_day, entry.created_at));
                oldest.truncate(batch);
                let mut runs: Vec<(CacheId, Vec<EntryRef>)> = Vec::new();
                for (id, entry) in oldest {
                    match runs.last_mut() {
                        Some((run_id, entries)) if *run_id == id => entries.push(entry),
                        _ => runs.push((id, vec![entry])),
                    }
                }
                for (id, entries) in runs {
                    let now = self.now();
                    let (removed, at_target) = self
                        .gc_transact_in(TxScope::TenantCache(tenant, id), move |tx| {
                            if tx.cache(&tenant, &id)?.is_none() {
                                return Ok((0, false));
                            }
                            let (live, _) = tx.tenant_bytes(&tenant)?;
                            if live <= target {
                                return Ok((0, true));
                            }
                            let excess = live - target;
                            let removal =
                                remove_entries(tx, &id, &entries, now, |freed| freed >= excess)?;
                            let (live, _) = tx.tenant_bytes(&tenant)?;
                            Ok((removal.entries, live <= target))
                        })
                        .await?;
                    total += removed;
                    if at_target {
                        return Ok(total);
                    }
                }
            }
        }
        Ok(total)
    }
}
