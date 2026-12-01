use laravel::prelude::*;
use oxabl_cache_core::domain::scope::{Scope, ScopeSet};
use oxabl_cache_core::usecases::Me;
use serde_json::{Value, json};

use crate::http::guards::Member;
use crate::services::caches::CacheEngine;

pub async fn show(
    Authenticated(member): Authenticated<Member>,
    caches: Inject<CacheEngine>,
) -> laravel::Result<Json<Value>> {
    let me = caches.me(&member.0).await?;

    Ok(Json(body(&me)))
}

/// The `GET /v1/me` body of docs/protocol.md; the page renders the same value.
pub fn body(me: &Me) -> Value {
    let caches: Vec<Value> = me
        .caches
        .iter()
        .map(|cache| {
            json!({
                "id": cache.id.to_string(),
                "display_name": cache.display_name,
                "scopes": scope_names(cache.scopes),
                "epoch": cache.epoch,
                "roster_version": cache.roster_version,
                "quota": {
                    "hard_bytes": cache.quota.hard_bytes,
                    "live_bytes": cache.quota.live_bytes,
                    "pending_bytes": cache.quota.pending_bytes,
                    "stored_bytes": cache.quota.stored_bytes,
                    "reclaimable_bytes": cache.quota.reclaimable_bytes,
                },
            })
        })
        .collect();

    json!({
        "tenant": me.tenant.to_string(),
        "principal": me.principal.to_string(),
        "tenant_admin": me.tenant_admin,
        "caches": caches,
    })
}

fn scope_names(scopes: ScopeSet) -> Vec<&'static str> {
    [
        Scope::Read,
        Scope::WritePersonal,
        Scope::WriteTrusted,
        Scope::CacheAdmin,
        Scope::TenantAdmin,
    ]
    .into_iter()
    .filter(|scope| scopes.contains(*scope))
    .map(Scope::name)
    .collect()
}
