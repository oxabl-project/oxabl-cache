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
    /// The client of each flow, resolved; `None` from a server older than flow client ids. A
    /// flow's secret is never read: this struct has no field for it.
    #[serde(default)]
    pub clients: Option<LoginClients>,
}

impl LoginConfig {
    /// The client id `oxabl-cache login` uses: the device flow's own, else `client_id`.
    pub fn device_client_id(&self) -> &str {
        self.clients
            .as_ref()
            .map_or(&self.client_id, |clients| &clients.device.client_id)
    }

    /// The client id join tokens carry, which an owner vault pins: the loopback flow's own, else
    /// `client_id`.
    pub fn loopback_client_id(&self) -> &str {
        self.clients
            .as_ref()
            .map_or(&self.client_id, |clients| &clients.loopback.client_id)
    }
}

/// The client of each flow in `login-config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginClients {
    pub device: LoginClient,
    pub loopback: LoginClient,
}

/// A flow's client id and whether the server accepts it yet. Its secret is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginClient {
    pub client_id: String,
    pub state: FlowState,
}

/// Whether the server accepts a flow's client id: at once, after the naming admin's first sign-in
/// with it, or not while another tenant holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowState {
    Active,
    Pending,
    Held,
}

/// The device flow (`oxabl-cache login`) or the loopback flow (`oxabl-cache join`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    Device,
    Loopback,
}

impl Flow {
    pub const ALL: [Self; 2] = [Self::Device, Self::Loopback];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Loopback => "loopback",
        }
    }
}

impl std::str::FromStr for Flow {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "device" => Ok(Self::Device),
            "loopback" => Ok(Self::Loopback),
            _ => Err(()),
        }
    }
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
    /// The cache's hard quota: its own, or else the tenant's.
    pub hard_bytes: u64,
    /// The cache's own hard quota; `None` while it follows the tenant's.
    #[serde(deserialize_with = "nullable")]
    pub own_hard_bytes: Option<u64>,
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
