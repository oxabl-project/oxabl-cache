//! The typed client of the cache server's `/v1` API, and the `.oxabl/cache.toml` renderer.
//!
//! The app reaches the server only through this protocol, with the signed-in member's own token.

mod admin;
pub mod cache_toml;
mod client;
mod error;
mod ids;
mod owner;
mod protocol;
mod tenant;

pub use admin::{
    AdminClient, AdminProof, ClaimCondition, CreatedTenant, NamedClient, NamedClients, NewTenant, Provisioning,
    ServerHealth, TenantLimits, UsageRow,
};
pub use cache_toml::{CacheToml, Login};
pub use client::{CacheClient, Limits};
pub use error::{Error, Refusal};
pub use ids::{CacheId, EventId, InvalidId, JoinRequestId, OwnerKey, SessionToken, TenantId};
pub use owner::{
    JOIN_LIST_BYTES_MAX, JoinBatch, JoinDecision, JoinRequest, ROSTER_BYTES_MAX, Roster, StoredVault, VAULT_BYTES_MAX,
    VaultWritten,
};
pub use protocol::{
    CacheInfo, CacheSummary, Flow, FlowState, GRANTS_MAX, Grant, LoginClient, LoginClients, LoginConfig, Me,
    NewSession, Quota, Store,
};
pub use tenant::{
    AccessPolicy, AdminCache, ApiToken, ClientSecret, FlowSet, Issuer, NewAccessPolicy, NewFlowClient, NewSignIn,
    PolicyGrant, PrincipalGrant, RequiredClaim, SavedPolicy, SecretChange, SignInClient, SignInClients, SignInIssuer,
    User, WorkloadPolicy,
};

use crate::config::mode::AppMode;

/// The client for `CACHE_SERVER_URL`, or an error naming the variable when it is not set.
pub fn from_mode(mode: &AppMode) -> laravel::Result<CacheClient> {
    let server = mode
        .cache_server_url
        .as_ref()
        .ok_or_else(|| laravel::Error::msg("CACHE_SERVER_URL is not set: the app has no cache server to call"))?;

    Ok(CacheClient::new(server, Limits::default()))
}
