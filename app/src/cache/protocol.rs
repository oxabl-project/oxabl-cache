use serde::{Deserialize, Deserializer, Serialize};

use super::ids::{CacheId, SessionToken, TenantId};

/// At most this many grants in one list, as the dashboard has always bounded them.
pub const GRANTS_MAX: usize = 1_000;

/// What a browser needs to start a sign-in (`GET /v1/auth/login-config`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginConfig {
    pub tenant: TenantId,
    pub issuer: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    /// The origin of the issuer's token endpoint, when the server could read its discovery document.
    #[serde(deserialize_with = "nullable")]
    pub token_endpoint_origin: Option<String>,
    /// The origin of the issuer's key set, when the server could read its discovery document.
    #[serde(deserialize_with = "nullable")]
    pub jwks_uri_origin: Option<String>,
}

/// A session the server issued for an ID token (`POST /v1/auth/oidc`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewSession {
    pub token: SessionToken,
    /// Unix seconds.
    pub expires_at: u64,
    #[serde(deserialize_with = "grants")]
    pub grants: Vec<Grant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// `None` for a tenant-wide grant.
    #[serde(deserialize_with = "nullable")]
    pub cache: Option<CacheId>,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quota {
    pub hard_bytes: u64,
    pub live_bytes: u64,
    pub pending_bytes: u64,
    pub stored_bytes: u64,
    pub reclaimable_bytes: u64,
}

/// The caller and the caches it holds a scope on (`GET /v1/me`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub tenant: TenantId,
    pub principal: String,
    pub tenant_admin: bool,
    pub caches: Vec<CacheSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheSummary {
    pub id: CacheId,
    pub display_name: String,
    pub scopes: Vec<String>,
    pub epoch: u64,
    pub roster_version: u64,
    pub quota: Quota,
}

/// One cache (`GET /v1/caches/{cache}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheInfo {
    pub id: CacheId,
    pub display_name: String,
    pub epoch: u64,
    pub roster_version: u64,
    pub dictionary_version: u64,
    pub store: Store,
    pub quota: Quota,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    pub kind: String,
}

/// A member that must be present, though its value may be `null`.
pub(super) fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

pub(super) fn grants<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Grant>, D::Error> {
    let grants = Vec::<Grant>::deserialize(deserializer)?;
    if grants.len() > GRANTS_MAX {
        return Err(serde::de::Error::custom(format_args!("at most {GRANTS_MAX} grants")));
    }

    Ok(grants)
}
