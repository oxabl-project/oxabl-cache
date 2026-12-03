//! The tenant's sign-in: the issuer people sign in with and the client id their ID tokens
//! carry as audience. A client id is held by one tenant at a time, and stays reserved
//! for a while after its release.

use crate::domain::oidc::{
    AUDIENCE_RESERVATION_SECS, AudiencePair, Issuer, SignIn, default_audience,
};
use crate::domain::principal::Caller;
use crate::domain::tenant::TenantStatus;
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::TenantId;
use crate::ports::metadata::MetaTx;
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::oidc_rules::check_client_id;
use crate::usecases::required_claim::RequiredClaimChange;

/// What the dashboard needs to start a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInConfig {
    /// The tenant.
    pub tenant: TenantId,
    /// The issuer people sign in with.
    pub issuer: String,
    /// The client id at the issuer; the audience a sign-in token carries.
    pub client_id: String,
    /// The name of the claim the issuer requires, never its value.
    pub required_claim: Option<String>,
}

/// A sign-in to set, with its proof.
#[derive(Debug, Clone)]
pub struct SignInSpec {
    /// The issuer, registered for the tenant.
    pub issuer: String,
    /// The client id of the tenant's registration at the issuer.
    pub client_id: String,
    /// A fresh ID token of the issuer for the client id, not used before. It must carry
    /// the issuer's required claim as it is after `required_claim`.
    pub id_token: String,
    /// What happens to the issuer's required claim.
    pub required_claim: RequiredClaimChange,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Sets the issuer and client id people sign in with. The issuer must be registered
    /// for the tenant, and `id_token` must prove the pair. A client id another tenant
    /// holds or released less than [`AUDIENCE_RESERVATION_SECS`] ago is a conflict; the
    /// tenant's previous client id is released. The issuer's required claim changes as
    /// `spec.required_claim` says; a shared issuer never ends up without one. Needs
    /// `tenant:admin`.
    pub async fn set_sign_in<V: IdentityVerifier>(
        &self,
        caller: &Caller,
        verifier: &V,
        spec: SignInSpec,
    ) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        check_client_id(&tenant, &spec.client_id)?;
        let url = spec.issuer.clone();
        let issuer = self
            .meta
            .read(move |tx| tx.issuer(&tenant, &url))
            .await?
            .ok_or_else(unregistered)?;
        let condition = self.changed_condition(&issuer, &spec.required_claim)?;
        let issuer = Issuer {
            required_claim: condition,
            ..issuer
        };
        let proof = self
            .prove_pair(verifier, &issuer, &spec.client_id, &spec.id_token)
            .await?;
        let wanted = SignIn {
            issuer: spec.issuer,
            client_id: spec.client_id,
        };
        let now = self.now();
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                tx.issuer(&tenant, &wanted.issuer)?
                    .ok_or_else(unregistered)?;
                proof.consume(tx, &tenant, now)?;
                tx.set_required_claim(&tenant, &wanted.issuer, issuer.required_claim.as_ref())?;
                let current = tx.sign_in(&tenant)?;
                if current.as_ref() == Some(&wanted) {
                    return Ok(());
                }
                claim(tx, &tenant, &wanted, now)?;
                if let Some(old) = current {
                    release(tx, &tenant, old, now)?;
                }
                tx.purge_audience_releases(now - AUDIENCE_RESERVATION_SECS)?;
                tx.set_sign_in(&tenant, Some(&wanted))
            })
            .await
    }

    /// Clears the sign-in. Its client id stays reserved for the tenant for
    /// [`AUDIENCE_RESERVATION_SECS`]. Needs `tenant:admin`.
    pub async fn clear_sign_in(&self, caller: &Caller) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        let now = self.now();
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                if let Some(old) = tx.sign_in(&tenant)? {
                    release(tx, &tenant, old, now)?;
                }
                tx.set_sign_in(&tenant, None)
            })
            .await
    }

    /// The sign-in settings of an active tenant, for anyone; `NotFound` when the
    /// tenant is unknown, suspended or has no sign-in issuer, alike.
    pub async fn sign_in_config(&self, tenant: TenantId) -> Result<SignInConfig> {
        let (sign_in, required_claim) = self
            .meta
            .read(move |tx| {
                let active = tx
                    .tenant(&tenant)?
                    .is_some_and(|found| found.status == TenantStatus::Active);
                if !active {
                    return Ok(None);
                }
                let Some(sign_in) = tx.sign_in(&tenant)? else {
                    return Ok(None);
                };
                let required_claim = tx
                    .issuer(&tenant, &sign_in.issuer)?
                    .and_then(|issuer| issuer.required_claim)
                    .map(|condition| condition.claim);
                Ok(Some((sign_in, required_claim)))
            })
            .await?
            .ok_or(Error::NotFound)?;
        Ok(SignInConfig {
            tenant,
            issuer: sign_in.issuer,
            client_id: sign_in.client_id,
            required_claim,
        })
    }
}

fn unregistered() -> Error {
    Error::bad_request("the issuer is not registered for this tenant")
}

/// Makes the tenant's issuer accept the client id, unless another tenant holds the pair
/// or released it within the reservation.
pub(crate) fn claim(
    tx: &mut dyn MetaTx,
    tenant: &TenantId,
    wanted: &SignIn,
    now: i64,
) -> Result<()> {
    if wanted.client_id == default_audience(tenant) {
        return Ok(());
    }
    let pair = AudiencePair {
        issuer: wanted.issuer.clone(),
        audience: wanted.client_id.clone(),
    };
    match tx.audience_holder(&pair)? {
        Some(holder) if holder == *tenant => return Ok(()),
        Some(_) => return Err(Error::Conflict(Conflict::AudienceHeld)),
        None => {}
    }
    if let Some(release) = tx.audience_release(&pair)? {
        let reserved = release.released_at > now - AUDIENCE_RESERVATION_SECS;
        if reserved && release.released_by != Some(*tenant) {
            return Err(Error::Conflict(Conflict::AudienceHeld));
        }
    }
    if tx.insert_audience(tenant, &pair)? {
        Ok(())
    } else {
        Err(Error::Conflict(Conflict::AudienceHeld))
    }
}

/// Releases the client id of a sign-in into the reservation, keeping it for the tenant.
pub(crate) fn release(tx: &mut dyn MetaTx, tenant: &TenantId, old: SignIn, now: i64) -> Result<()> {
    if old.client_id == default_audience(tenant) {
        return Ok(());
    }
    let pair = AudiencePair {
        issuer: old.issuer,
        audience: old.client_id,
    };
    tx.release_audience(tenant, &pair, Some(tenant), now)?;
    Ok(())
}
