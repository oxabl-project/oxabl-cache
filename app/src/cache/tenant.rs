use serde::{Deserialize, Serialize};

use super::ids::CacheId;
use super::protocol::{FlowState, Grant, grants, nullable};

/// A cache as a tenant administrator lists it (`GET /v1/tenant/caches`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminCache {
    pub id: CacheId,
    pub display_name: String,
    pub retention_days: u64,
    /// The hard quota in force.
    pub hard_bytes: u64,
    /// The cache's own hard quota; `None` while it follows the tenant's.
    #[serde(deserialize_with = "nullable")]
    pub own_hard_bytes: Option<u64>,
    pub epoch: u64,
    pub roster_version: u64,
    pub live_bytes: u64,
    pub pending_bytes: u64,
    pub created_at: u64,
}

/// An API token, without its secret (`GET /v1/tenant/tokens`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: String,
    pub name: String,
    pub principal: String,
    pub created_at: u64,
    pub expires_at: u64,
    #[serde(deserialize_with = "nullable")]
    pub revoked_at: Option<u64>,
    #[serde(deserialize_with = "grants")]
    pub grants: Vec<Grant>,
}

/// A person, keyed by issuer and subject (`GET /v1/tenant/users`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub label: String,
    pub created_at: u64,
    #[serde(deserialize_with = "nullable")]
    pub disabled_at: Option<u64>,
}

/// A standing grant of one principal (`GET /v1/tenant/grants`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrincipalGrant {
    pub principal: String,
    #[serde(deserialize_with = "nullable")]
    pub cache: Option<CacheId>,
    pub scopes: Vec<String>,
}

/// A registered OIDC issuer (`GET /v1/tenant/oidc/issuers`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issuer {
    pub issuer: String,
    pub shape: String,
    /// The client ids its ID tokens may carry as audience, besides the tenant's default one.
    pub audiences: Vec<String>,
    /// The claim every ID token of this issuer must carry for the tenant; the server never returns
    /// its value.
    #[serde(deserialize_with = "nullable")]
    pub required_claim: Option<RequiredClaim>,
    /// The origin of the issuer's token endpoint, when the server could read its discovery document.
    #[serde(deserialize_with = "nullable")]
    pub token_endpoint_origin: Option<String>,
    /// The origin of the issuer's key set, when the server could read its discovery document.
    #[serde(deserialize_with = "nullable")]
    pub jwks_uri_origin: Option<String>,
    pub created_at: u64,
}

/// An organization restriction on an issuer: the name of the claim, never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredClaim {
    pub claim: String,
}

/// A workload trust policy (`GET /v1/tenant/oidc/policies`). The server never returns claim values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadPolicy {
    pub name: String,
    pub issuer: String,
    pub claims: Vec<String>,
    #[serde(deserialize_with = "grants")]
    pub grants: Vec<Grant>,
    pub created_at: u64,
}

/// The issuer people sign in with (`GET /v1/tenant/sign-in`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInIssuer {
    pub issuer: String,
    pub client_id: String,
    /// The client of each flow; `None` from a server older than flow client ids.
    #[serde(default)]
    pub clients: Option<SignInClients>,
}

/// The device and loopback flows' clients, as a tenant admin reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInClients {
    pub device: SignInClient,
    pub loopback: SignInClient,
}

/// A flow's client id, its state and whether it has a secret. The server never returns the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInClient {
    pub client_id: String,
    pub state: FlowState,
    /// Unix seconds, while the id is pending.
    #[serde(deserialize_with = "nullable")]
    pub pending_until: Option<u64>,
    pub secret_set: bool,
}

/// A flow client's secret, as an admin typed it. It goes only to the cache server: `Debug` hides it
/// and nothing serializes it but the request body.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientSecret(String);

impl ClientSecret {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ClientSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClientSecret(..)")
    }
}

impl Serialize for ClientSecret {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// What `PUT /v1/tenant/sign-in/clients/{flow}` does with the flow's secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretChange {
    Keep,
    Remove,
    Set(ClientSecret),
}

/// The body of `PUT /v1/tenant/sign-in/clients/{flow}` without a proof: the id waits for the
/// naming admin's first sign-in with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFlowClient {
    pub client_id: String,
    pub secret: SecretChange,
}

impl Serialize for NewFlowClient {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("client_id", &self.client_id)?;
        match &self.secret {
            SecretChange::Keep => {}
            SecretChange::Remove => map.serialize_entry("client_secret", &None::<String>)?,
            SecretChange::Set(secret) => map.serialize_entry("client_secret", secret)?,
        }
        map.end()
    }
}

/// What the server did with a flow client id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowSet {
    /// Accepted at once (204): the tenant holds it already, or only its secret changed.
    Done,
    /// Waits for the naming admin's first sign-in with it, until `pending_until` (Unix seconds).
    Pending { pending_until: u64 },
}

/// The body of `PUT /v1/tenant/sign-in`: the pair and an ID token of the issuer for the client id,
/// as proof that the tenant owns the registration.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct NewSignIn {
    pub issuer: String,
    pub client_id: String,
    pub id_token: String,
}

impl std::fmt::Debug for NewSignIn {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NewSignIn")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// An access policy (`GET /v1/tenant/access-policies`). The server never returns the claim value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessPolicy {
    pub name: String,
    pub issuer: String,
    pub claim: String,
    #[serde(deserialize_with = "grants")]
    pub grants: Vec<Grant>,
    pub created_at: u64,
}

/// The body of `POST /v1/tenant/access-policies`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewAccessPolicy {
    pub name: String,
    pub issuer: String,
    pub claim: String,
    pub value: String,
    pub grants: Vec<PolicyGrant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyGrant {
    pub cache: CacheId,
    pub scopes: Vec<String>,
}

/// The answer to creating an access policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPolicy {
    pub name: String,
    /// `false` when an identical policy already existed (200 rather than 201).
    pub created: bool,
}
