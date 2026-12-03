//! The audiences issuers accept, their reservation after release, and used proof tokens.

use crate::domain::oidc::AudiencePair;
use crate::error::Result;
use crate::ids::TenantId;

/// The release of an (issuer, audience) pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudienceRelease {
    /// The tenant that released it; `None` when the tenant is deleted.
    pub released_by: Option<TenantId>,
    /// Release time, unix seconds.
    pub released_at: i64,
}

/// Queries and writes of accepted audiences. A pair is held by at most one tenant across
/// the whole installation.
pub trait AudiencesTx {
    /// The tenant whose issuer accepts the pair.
    fn audience_holder(&self, pair: &AudiencePair) -> Result<Option<TenantId>>;
    /// The pair's last release, until it is claimed again or purged.
    fn audience_release(&self, pair: &AudiencePair) -> Result<Option<AudienceRelease>>;
    /// Adds the audience to the tenant's registered issuer and forgets the pair's release;
    /// `false` when a tenant holds the pair already.
    fn insert_audience(&mut self, tenant: &TenantId, pair: &AudiencePair) -> Result<bool>;
    /// Removes the audience from the tenant's issuer and records its release at `now`;
    /// `false` when the tenant did not hold it.
    fn release_audience(
        &mut self,
        tenant: &TenantId,
        pair: &AudiencePair,
        released_by: Option<&TenantId>,
        now: i64,
    ) -> Result<bool>;
    /// Forgets the releases made before `before`.
    fn purge_audience_releases(&mut self, before: i64) -> Result<()>;
    /// Forgets the release of one pair, which frees it at once.
    fn forget_audience_release(&mut self, pair: &AudiencePair) -> Result<()>;
    /// Records the id of a proof token of `issuer` as used for `tenant` until
    /// `expires_at`, and forgets the ids expired at `now`; `false` when the id was used
    /// before.
    fn consume_id_token(
        &mut self,
        tenant: &TenantId,
        issuer: &str,
        token_id: &str,
        expires_at: i64,
        now: i64,
    ) -> Result<bool>;
    /// The tenant a used proof token was recorded for, until it is forgotten.
    fn id_token_tenant(&self, issuer: &str, token_id: &str) -> Result<Option<TenantId>>;
}
