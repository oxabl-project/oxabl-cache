//! Threshold events: tokens close to expiry and quotas nearly or fully used. Each threshold
//! leaves a mark, so a notice is raised once per crossing, not once per scan.

use crate::domain::event::{
    EventData, EventKind, QUOTA_FULL_PERMILLE, QUOTA_REARM_PERMILLE, QUOTA_WARNING_PERMILLE,
    TOKEN_NOTICE_DAYS,
};
use crate::engine::Engine;
use crate::error::Result;
use crate::ids::{CacheId, TenantId};
use crate::ports::{Clock, MetaTx, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::events::raise;

const DAY_SECS: i64 = 24 * 60 * 60;
/// Tokens looked at in one scan.
const TOKEN_SCAN: usize = 10_000;
const QUOTA_WARNED: u32 = 1;
const QUOTA_FULL: u32 = 2;

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Raises `token.expiring`, `quota.warning` and `quota.full` for thresholds crossed since
    /// the last scan and returns how many it raised. Nothing without an event sink. Only the
    /// leader.
    pub async fn scan_event_thresholds(&self) -> Result<u64> {
        if !self.config.events {
            return Ok(0);
        }
        let now = self.now();
        self.gc_transact_in(TxScope::Global, move |tx| {
            Ok(token_notices(tx, now)? + quota_notices(tx, now)?)
        })
        .await
    }
}

/// A token gets the notice of the nearest threshold it has reached, once; a threshold longer
/// than the token's whole lifetime is skipped.
fn token_notices(tx: &mut dyn MetaTx, now: i64) -> Result<u64> {
    let horizon = i64::from(TOKEN_NOTICE_DAYS[0]) * DAY_SECS;
    let mut raised = 0;
    for token in tx.expiring_tokens(now, now + horizon, TOKEN_SCAN)? {
        let remaining = token.expires_at - now;
        let lifetime = token.expires_at - token.created_at;
        let reached = TOKEN_NOTICE_DAYS
            .into_iter()
            .filter(|days| {
                let threshold = i64::from(*days) * DAY_SECS;
                remaining <= threshold && lifetime > threshold
            })
            .min();
        let Some(days) = reached else {
            continue;
        };
        let subject = format!("token:{}", token.id);
        if tx
            .event_mark(&subject)?
            .is_some_and(|marked| marked <= days)
        {
            continue;
        }
        let data = EventData::new()
            .text("tenant", &token.tenant.to_string())
            .text("token", &token.id.to_string())
            .text("principal", &token.principal.to_string())
            .int("expires_at", token.expires_at)
            .int("days", i64::from(days));
        let dedup = format!("{}:{}:{days}", EventKind::TokenExpiring.name(), token.id);
        if raise(
            tx,
            true,
            EventKind::TokenExpiring,
            token.tenant,
            data,
            Some(dedup),
            now,
        )? {
            raised += 1;
        }
        tx.set_event_mark(&subject, &token.tenant, days, token.expires_at)?;
    }
    Ok(raised)
}

fn quota_notices(tx: &mut dyn MetaTx, now: i64) -> Result<u64> {
    let mut raised = 0;
    for cache in tx.all_caches()? {
        let used = cache.live_bytes.saturating_add(cache.pending_bytes);
        raised += quota_notice(
            tx,
            cache.tenant,
            Some(cache.id),
            used,
            cache.hard_bytes,
            now,
        )?;
    }
    for tenant in tx.all_tenants()? {
        if let Some(quota) = tenant.hard_bytes {
            let (live, pending) = tx.tenant_bytes(&tenant.id)?;
            raised += quota_notice(
                tx,
                tenant.id,
                None,
                live.saturating_add(pending),
                quota,
                now,
            )?;
        }
    }
    Ok(raised)
}

/// Raises the notice of a quota, a cache's or (without `cache`) a tenant's, that crossed a
/// threshold. A notice is raised again only after usage fell below the re-arm share.
fn quota_notice(
    tx: &mut dyn MetaTx,
    tenant: TenantId,
    cache: Option<CacheId>,
    used: u64,
    quota: u64,
    now: i64,
) -> Result<u64> {
    let permille = if quota == 0 {
        QUOTA_FULL_PERMILLE
    } else {
        u64::try_from(u128::from(used) * 1000 / u128::from(quota)).unwrap_or(u64::MAX)
    };
    let subject = match cache {
        Some(cache) => format!("quota:{cache}"),
        None => format!("quota:{tenant}"),
    };
    let level = tx.event_mark(&subject)?.unwrap_or(0);
    let (kind, reached) = if permille >= QUOTA_FULL_PERMILLE && level < QUOTA_FULL {
        (EventKind::QuotaFull, QUOTA_FULL)
    } else if permille >= QUOTA_WARNING_PERMILLE && level < QUOTA_WARNED {
        (EventKind::QuotaWarning, QUOTA_WARNED)
    } else {
        if permille < QUOTA_REARM_PERMILLE && level > 0 {
            tx.clear_event_mark(&subject)?;
        }
        return Ok(0);
    };
    let data = EventData::new().text("tenant", &tenant.to_string());
    let data = match cache {
        Some(cache) => data.text("cache", &cache.to_string()),
        None => data.null("cache"),
    };
    let data = data
        .int("used_bytes", i64::try_from(used).unwrap_or(i64::MAX))
        .int("quota_bytes", i64::try_from(quota).unwrap_or(i64::MAX));
    raise(tx, true, kind, tenant, data, None, now)?;
    tx.set_event_mark(&subject, &tenant, reached, i64::MAX)?;
    Ok(1)
}
