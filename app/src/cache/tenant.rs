use serde::{Deserialize, Serialize};

use super::ids::CacheId;
use super::protocol::{Grant, grants, nullable};

/// A cache as a tenant administrator lists it (`GET /v1/tenant/caches`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminCache {
    pub id: CacheId,
    pub display_name: String,
    pub retention_days: u64,
    pub hard_bytes: u64,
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
