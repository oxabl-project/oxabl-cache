//! `tenant cache quota show|set|clear`: a cache's own hard quota.

use oxabl_cache_client::TenantCacheInfo;
use serde_json::json;

use super::open;
use crate::cli::{CacheQuotaCommand, TargetArgs, TenantCacheCommand};
use crate::context::Context;
use crate::failure::Failure;
use crate::output::print_json;

pub async fn run(
    context: &Context,
    target: &TargetArgs,
    command: TenantCacheCommand,
) -> Result<(), Failure> {
    let TenantCacheCommand::Quota(command) = command;
    let (admin, site) = open(context, target).await?;
    let pick = |cache: Option<String>| {
        cache
            .or_else(|| site.cache.clone())
            .ok_or_else(|| Failure::usage("no cache: pass --cache or run in the repository"))
    };
    let info = match command {
        CacheQuotaCommand::Show { cache } => {
            let cache = pick(cache)?;
            admin
                .list_caches()
                .await?
                .into_iter()
                .find(|info| info.id == cache)
                .ok_or_else(|| Failure::usage(format!("the tenant has no cache {cache}")))?
        }
        CacheQuotaCommand::Set { size, cache } => {
            let bytes = parse_size(&size)?;
            if bytes == 0 {
                return Err(Failure::usage(
                    "a cache's own quota must be more than 0; `clear` lets it follow the tenant's",
                ));
            }
            admin
                .set_cache_hard_bytes(&pick(cache)?, Some(bytes))
                .await?
        }
        CacheQuotaCommand::Clear { cache } => {
            admin.set_cache_hard_bytes(&pick(cache)?, None).await?
        }
    };
    report(context, &info);
    Ok(())
}

fn report(context: &Context, info: &TenantCacheInfo) {
    if context.json {
        print_json(&json!({
            "id": info.id,
            "display_name": info.display_name,
            "hard_bytes": info.hard_bytes,
            "own_hard_bytes": info.own_hard_bytes,
        }));
        return;
    }
    let source = match info.own_hard_bytes {
        Some(_) => "the cache's own",
        None => "follows the tenant's",
    };
    println!(
        "{} ({}): {} bytes hard, {source}",
        info.display_name, info.id, info.hard_bytes
    );
}

/// `4096` (bytes) or an integer with `B`, `KiB`, `MiB`, `GiB` or `TiB`.
fn parse_size(text: &str) -> Result<u64, Failure> {
    let split = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    let factor: u64 = match unit {
        "" | "B" => 1,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        "TiB" => 1 << 40,
        _ => return Err(bad_size(text)),
    };
    let value: u64 = digits.parse().map_err(|_| bad_size(text))?;
    value.checked_mul(factor).ok_or_else(|| bad_size(text))
}

fn bad_size(text: &str) -> Failure {
    Failure::usage(format!(
        "invalid size '{text}': use an integer with B, KiB, MiB, GiB or TiB"
    ))
}
