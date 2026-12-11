//! The tenant's caches and the own hard quota of each.

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::webhooks::is_id;
use super::{TenantAdmin, TenantError, parse};

/// A cache as its tenant's administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TenantCacheInfo {
    /// `c_…`.
    pub id: String,
    pub display_name: String,
    pub retention_days: u32,
    /// The cache's hard quota: its own, or else the tenant's.
    pub hard_bytes: u64,
    /// The cache's own hard quota; `None` while it follows the tenant's.
    pub own_hard_bytes: Option<u64>,
    pub live_bytes: u64,
    pub pending_bytes: u64,
    pub created_at: i64,
}

#[derive(Deserialize)]
struct Listing {
    caches: Vec<TenantCacheInfo>,
}

impl TenantAdmin {
    /// Every cache of the tenant.
    pub async fn list_caches(&self) -> Result<Vec<TenantCacheInfo>, TenantError> {
        let answer = self.send(Method::GET, "/v1/tenant/caches", None).await?;
        Ok(parse::<Listing>(&answer)?.caches)
    }

    /// Sets the own hard quota of the cache `cache`, `c_…`, at most the tenant's; `None`
    /// clears it, and the cache follows the tenant's hard quota again.
    pub async fn set_cache_hard_bytes(
        &self,
        cache: &str,
        own_hard_bytes: Option<u64>,
    ) -> Result<TenantCacheInfo, TenantError> {
        if !is_id(cache, "c_") {
            return Err(TenantError::Invalid("a cache id is c_ and base32 text"));
        }
        let body = json!({ "hard_bytes": own_hard_bytes });
        let answer = self
            .send(
                Method::PUT,
                &format!("/v1/tenant/caches/{cache}/quota"),
                Some(&body),
            )
            .await?;
        parse(&answer)
    }
}
