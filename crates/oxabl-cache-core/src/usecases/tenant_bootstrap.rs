//! The first human administrator of a tenant, named by an operator: by issuer and
//! subject, or by an ID token that also proves the tenant's sign-in pair.

use crate::domain::admin_invite::{AdminBound, AdminVia};
use crate::domain::oidc::{Issuer, IssuerShape, default_audience};
use crate::domain::scope::{Grant, Scope, ScopeSet};
use crate::domain::tenant::TenantStatus;
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::{CredentialId, PrincipalId, TenantId};
use crate::ports::TxScope;
use crate::ports::metadata::{MetaTx, User};
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler};
use crate::usecases::events::raise_admin_bound;
use crate::usecases::oidc_rules::{check_client_id, check_issuer_url};
use crate::usecases::required_claim::{RequiredClaim, RequiredClaimChange};
use crate::usecases::sign_in::{
    NamedClients, check_named, live_sign_in, moved_sign_in, replace_sign_in, with_named,
};

const SUBJECT_CLAIM: &str = "sub";

/// An administrator proven by an ID token for the tenant's sign-in pair.
#[derive(Debug, Clone)]
pub struct AdminProof {
    /// The issuer people of the tenant sign in with.
    pub issuer: String,
    /// The client id of the tenant's registration at the issuer.
    pub client_id: String,
    /// A fresh ID token of the issuer for the client id, not used before. Its subject
    /// becomes the administrator.
    pub id_token: String,
    /// The claim every token of the issuer must carry for the tenant, the proof
    /// included; it replaces a stored one. A shared issuer needs one.
    pub required_claim: Option<RequiredClaim>,
    /// Client ids of the device and loopback flows, pending until the token's subject signs
    /// in with each.
    pub clients: NamedClients,
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Binds a human `tenant:admin` principal to an issuer and subject, registering the
    /// issuer for the tenant when it is not yet (after the verifier vetted it; a shared
    /// issuer is refused, as it needs a required claim), and returns the principal and
    /// whether it is new. Doing it again for the same subject returns the
    /// same principal. For operators; the caller authenticated as `operator`, which a new
    /// administrator's `admin.bound` event names.
    pub async fn bootstrap_tenant_admin<V: IdentityVerifier>(
        &self,
        verifier: &V,
        operator: CredentialId,
        tenant: TenantId,
        issuer: String,
        subject: String,
    ) -> Result<(PrincipalId, bool)> {
        if subject.is_empty() || subject.len() > 512 || subject.chars().any(char::is_control) {
            return Err(Error::bad_request(
                "a subject is 1 to 512 printable characters",
            ));
        }
        check_issuer_url(&issuer)?;
        if self.active_tenant_issuer(tenant, &issuer).await?.is_none() {
            self.require_claim_if_shared(&issuer, None)?;
            verifier.probe_issuer(&issuer).await?;
        }
        let now = self.now();
        let events = self.config.events;
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                if tx.issuer(&tenant, &issuer)?.is_none() {
                    tx.insert_issuer(&admin_issuer(tenant, issuer.clone(), now))?;
                }
                let bound = bind_admin(tx, &tenant, &issuer, &subject, now)?;
                raise_operator_bound(tx, events, tenant, bound, operator, now)?;
                Ok(bound)
            })
            .await
    }

    /// Binds the subject of `proof.id_token` as a `tenant:admin` principal and makes the
    /// proven (issuer, client id) pair the tenant's sign-in, registering the issuer when
    /// it is not yet. The token must carry the issuer's required claim, `proof`'s when it
    /// names one. A pair another tenant holds or reserved is a conflict. Returns the
    /// principal and whether it is new. For operators; the caller authenticated as
    /// `operator`, which a new administrator's `admin.bound` event names.
    pub async fn bootstrap_tenant_admin_with_proof<V: IdentityVerifier>(
        &self,
        verifier: &V,
        operator: CredentialId,
        tenant: TenantId,
        proof: AdminProof,
    ) -> Result<(PrincipalId, bool)> {
        check_issuer_url(&proof.issuer)?;
        check_client_id(&tenant, &proof.client_id)?;
        check_named(&tenant, &proof.client_id, &proof.clients)?;
        let now = self.now();
        let change = match proof.required_claim {
            Some(wanted) => RequiredClaimChange::Set(wanted),
            None => RequiredClaimChange::Keep,
        };
        let issuer = match self.active_tenant_issuer(tenant, &proof.issuer).await? {
            Some(registered) => Issuer {
                required_claim: self.changed_condition(&registered, &change)?,
                ..registered
            },
            None => {
                let fresh = admin_issuer(tenant, proof.issuer.clone(), now);
                let required_claim = self.changed_condition(&fresh, &change)?;
                verifier.probe_issuer(&proof.issuer).await?;
                Issuer {
                    required_claim,
                    ..fresh
                }
            }
        };
        let proven = self
            .prove_pair(verifier, &issuer, &proof.client_id, &proof.id_token)
            .await?;
        let (client_id, clients) = (proof.client_id, proof.clients);
        let events = self.config.events;
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                require_active(tx, &tenant)?;
                if tx.issuer(&tenant, &issuer.url)?.is_none() {
                    tx.insert_issuer(&issuer)?;
                } else {
                    tx.set_required_claim(&tenant, &issuer.url, issuer.required_claim.as_ref())?;
                }
                proven.consume(tx, &tenant, now)?;
                let current = live_sign_in(tx, &tenant, now)?;
                let moved = moved_sign_in(current.as_ref(), issuer.url.clone(), client_id);
                let wanted = with_named(moved, &clients, &proven.subject, now);
                if current.as_ref() != Some(&wanted) {
                    replace_sign_in(tx, &tenant, current.as_ref(), Some(&wanted), now)?;
                }
                let bound = bind_admin(tx, &tenant, &wanted.issuer, &proven.subject, now)?;
                raise_operator_bound(tx, events, tenant, bound, operator, now)?;
                Ok(bound)
            })
            .await
    }

    /// The tenant's registration of `url`, once the tenant is known to be active.
    async fn active_tenant_issuer(&self, tenant: TenantId, url: &str) -> Result<Option<Issuer>> {
        let url = url.to_owned();
        self.meta
            .read(move |tx| {
                require_active(tx, &tenant)?;
                tx.issuer(&tenant, &url)
            })
            .await
    }
}

/// Raises `admin.bound` for an administrator an operator named, when it is new.
fn raise_operator_bound(
    tx: &mut dyn MetaTx,
    events: bool,
    tenant: TenantId,
    (principal, created): (PrincipalId, bool),
    operator: CredentialId,
    now: i64,
) -> Result<()> {
    if created {
        let bound = AdminBound {
            tenant,
            principal,
            via: AdminVia::Operator { operator },
        };
        raise_admin_bound(tx, events, &bound, now)?;
    }
    Ok(())
}

fn require_active(tx: &dyn MetaTx, tenant: &TenantId) -> Result<()> {
    match tx.tenant(tenant)?.map(|found| found.status) {
        None => Err(Error::NotFound),
        Some(TenantStatus::Suspended) => Err(Error::TenantSuspended),
        Some(TenantStatus::Active) => Ok(()),
    }
}

/// The registration of an issuer an operator names for an administrator: people are
/// known by their subject.
pub(crate) fn admin_issuer(tenant: TenantId, url: String, now: i64) -> Issuer {
    Issuer {
        tenant,
        url,
        shape: IssuerShape::Custom,
        id_claims: vec![SUBJECT_CLAIM.to_owned()],
        audiences: vec![default_audience(&tenant)],
        required_claim: None,
        created_at: now,
    }
}

/// Binds `tenant:admin` to the subject at the issuer: a new user, or the user that is
/// already the tenant's administrator. Any other user of that subject is a conflict.
pub(crate) fn bind_admin(
    tx: &mut dyn MetaTx,
    tenant: &TenantId,
    issuer: &str,
    subject: &str,
    now: i64,
) -> Result<(PrincipalId, bool)> {
    if let Some(existing) = tx.user_by_subject(tenant, issuer, subject)? {
        let admin = tx
            .grants_of(&existing.id)?
            .iter()
            .any(|grant| grant.cache.is_none() && grant.scopes.contains(Scope::TenantAdmin));
        return if admin && existing.disabled_at.is_none() {
            Ok((existing.id, false))
        } else {
            Err(Error::Conflict(Conflict::Exists))
        };
    }
    let user = User {
        id: PrincipalId::random(),
        tenant: *tenant,
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        label: "tenant administrator".to_owned(),
        created_at: now,
        disabled_at: None,
    };
    if !tx.insert_user(&user)? {
        return Err(Error::Conflict(Conflict::Exists));
    }
    tx.set_grant(
        tenant,
        &user.id,
        &Grant {
            cache: None,
            scopes: ScopeSet::EMPTY.with(Scope::TenantAdmin),
        },
    )?;
    Ok((user.id, true))
}
