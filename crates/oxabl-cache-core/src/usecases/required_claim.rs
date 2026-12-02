//! The claim every token of an issuer must carry for a tenant: the organization
//! restriction of a shared issuer, checked right after a token verifies and before
//! anything that grants.

use crate::domain::oidc::{ClaimCondition, Issuer};
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::TenantId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, VerifiedIdentity};
use crate::usecases::oidc_rules::{check_claim_name, is_shared_issuer};
use subtle::ConstantTimeEq;

const MAX_VALUE_BYTES: usize = 512;

/// A required claim to set: the claim and the value every token must carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredClaim {
    /// The claim, such as `hd` or `tid`.
    pub claim: String,
    /// The value the claim must hold or, for an array claim, contain.
    pub value: String,
}

/// What a sign-in change does to the issuer's required claim.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RequiredClaimChange {
    /// The stored claim, if any, stays and applies.
    #[default]
    Keep,
    /// The claim replaces the stored one.
    Set(RequiredClaim),
    /// The stored claim is removed; refused on a shared issuer.
    Clear,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// The stored form of `wanted` on the tenant's `issuer`. `NotConfigured` without a
    /// claim key.
    pub(crate) fn required_condition(
        &self,
        tenant: &TenantId,
        issuer: &str,
        wanted: &RequiredClaim,
    ) -> Result<ClaimCondition> {
        let key = self
            .config
            .claim_key
            .as_ref()
            .ok_or(Error::NotConfigured("the claim hash key"))?;
        check_claim_name(&wanted.claim)?;
        if wanted.value.is_empty() || wanted.value.len() > MAX_VALUE_BYTES {
            return Err(Error::bad_request(
                "a required claim value is 1 to 512 bytes",
            ));
        }
        Ok(ClaimCondition {
            value_hash: key.hash(tenant, issuer, &wanted.claim, &wanted.value),
            claim: wanted.claim.clone(),
        })
    }

    /// The condition an issuer ends up with after `change`, refused when a shared issuer
    /// would end up without one.
    pub(crate) fn changed_condition(
        &self,
        issuer: &Issuer,
        change: &RequiredClaimChange,
    ) -> Result<Option<ClaimCondition>> {
        let condition = match change {
            RequiredClaimChange::Keep => issuer.required_claim.clone(),
            RequiredClaimChange::Set(wanted) => {
                Some(self.required_condition(&issuer.tenant, &issuer.url, wanted)?)
            }
            RequiredClaimChange::Clear => None,
        };
        self.require_claim_if_shared(&issuer.url, condition.as_ref())?;
        Ok(condition)
    }

    /// Refuses a shared issuer without a required claim.
    pub(crate) fn require_claim_if_shared(
        &self,
        issuer: &str,
        condition: Option<&ClaimCondition>,
    ) -> Result<()> {
        if condition.is_none() && is_shared_issuer(issuer, &self.config.shared_issuers) {
            return Err(Error::bad_request(
                "a shared issuer needs required_claim: the claim and value that name your \
                 organization, such as hd for Google or tid for Entra ID",
            ));
        }
        Ok(())
    }

    /// Whether the verified token carries the issuer's required claim; `true` when the
    /// issuer has none. `NotConfigured` when one is stored but the claim key is gone.
    pub(crate) fn carries_required_claim(
        &self,
        issuer: &Issuer,
        identity: &VerifiedIdentity,
    ) -> Result<bool> {
        let Some(condition) = &issuer.required_claim else {
            return Ok(true);
        };
        let key = self
            .config
            .claim_key
            .as_ref()
            .ok_or(Error::NotConfigured("the claim hash key"))?;
        let carried = identity.issuer == issuer.url
            && identity
                .claims
                .iter()
                .chain(&identity.members)
                .filter(|(name, _)| *name == condition.claim)
                .any(|(_, value)| {
                    let hash = key.hash(&issuer.tenant, &issuer.url, &condition.claim, value);
                    bool::from(hash.ct_eq(&condition.value_hash))
                });
        Ok(carried)
    }
}
