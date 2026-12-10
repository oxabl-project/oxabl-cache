//! Threshold events: tokens close to expiry and quotas nearly or fully used. Each threshold
//! leaves a mark, so a notice is raised once per crossing, not once per scan.

use crate::domain::event::{
    EventData, EventKind, QUOTA_FULL_PERMILLE, QUOTA_REARM_PERMILLE, QUOTA_WARNING_PERMILLE,
    TOKEN_NOTICE_DAYS,
};
use crate::engine::Engine;
use crate::error::Result;
use crate::ids::{CacheId, EventId, TenantId};
use crate::ports::{Clock, MetaTx, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::events::{fan_out, raise};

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
    /// the last scan and returns how many it raised. The event sink hears of each; a cache's
    /// webhooks hear of its quota. Nothing without an event sink or a webhook. Only the
    /// leader.
    pub async fn scan_event_thresholds(&self) -> Result<u64> {
        let events = self.config.events;
        if !events && !self.meta.read(|tx| tx.any_webhook()).await? {
            return Ok(0);
        }
        let now = self.now();
        let default_hard_bytes = self.config.default_hard_bytes;
        self.gc_transact_in(TxScope::Global, move |tx| {
            let tokens = match events {
                true => token_notices(tx, now)?,
                false => 0,
            };
            Ok(tokens + quota_notices(tx, events, default_hard_bytes, now)?)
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

fn quota_notices(
    tx: &mut dyn MetaTx,
    events: bool,
    default_hard_bytes: u64,
    now: i64,
) -> Result<u64> {
    let mut raised = 0;
    let tenants = tx.all_tenants()?;
    for cache in tx.all_caches()? {
        let used = cache.live_bytes.saturating_add(cache.pending_bytes);
        let tenant_hard_bytes = tenants
            .iter()
            .find(|tenant| tenant.id == cache.tenant)
            .and_then(|tenant| tenant.hard_bytes);
        raised += quota_notice(
            tx,
            cache.tenant,
            Some(cache.id),
            used,
            cache.hard_bytes(tenant_hard_bytes, default_hard_bytes),
            events,
            now,
        )?;
    }
    for tenant in tenants {
        if let Some(quota) = tenant.hard_bytes {
            let (live, pending) = tx.tenant_bytes(&tenant.id)?;
            raised += quota_notice(
                tx,
                tenant.id,
                None,
                live.saturating_add(pending),
                quota,
                events,
                now,
            )?;
        }
    }
    Ok(raised)
}

/// Raises the notice of a quota, a cache's or (without `cache`) a tenant's, that crossed a
/// threshold: to the event sink when `events`, and to the cache's webhooks. A notice is
/// raised again only after usage fell below the re-arm share.
fn quota_notice(
    tx: &mut dyn MetaTx,
    tenant: TenantId,
    cache: Option<CacheId>,
    used: u64,
    quota: u64,
    events: bool,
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
    let used = i64::try_from(used).unwrap_or(i64::MAX);
    let quota = i64::try_from(quota).unwrap_or(i64::MAX);
    let data = data.int("used_bytes", used).int("quota_bytes", quota);
    if let Some(cache) = cache {
        let hook_data = EventData::new()
            .text("cache", &cache.to_string())
            .int("used_bytes", used)
            .int("quota_bytes", quota);
        let dedup = format!("{}:{}", kind.name(), EventId::random());
        fan_out(tx, kind, tenant, &cache, hook_data, &dedup, now)?;
    }
    raise(tx, events, kind, tenant, data, None, now)?;
    tx.set_event_mark(&subject, &tenant, reached, i64::MAX)?;
    Ok(1)
}
