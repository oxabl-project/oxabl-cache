//! The tenant's sign-in: the issuer people sign in with and the client id their ID tokens
//! carry as audience, with an optional client id of its own for the device and loopback
//! flows. A client id is held by one tenant at a time, and stays reserved for a while after
//! its release.

use crate::domain::oidc::{
    AUDIENCE_RESERVATION_SECS, AudiencePair, ClientSecret, Flow, FlowClient, FlowState, Issuer,
    PENDING_CLIENT_SECS, SignIn, default_audience,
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

const MAX_SECRET_BYTES: usize = 256;

/// What a client needs to start a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInConfig {
    /// The tenant.
    pub tenant: TenantId,
    /// The issuer people sign in with.
    pub issuer: String,
    /// The client id at the issuer; the audience a browser sign-in token carries.
    pub client_id: String,
    /// The name of the claim the issuer requires, never its value.
    pub required_claim: Option<String>,
    /// The client the device flow uses.
    pub device: FlowConfig,
    /// The client the loopback flow uses.
    pub loopback: FlowConfig,
}

/// The client one flow uses, resolved: its own client id, else the sign-in's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowConfig {
    /// The client id the flow uses.
    pub client_id: String,
    /// Whether it is proven; a flow without its own client id is `Active`.
    pub state: FlowState,
    /// The installed-app client's secret, when it has one.
    pub secret: Option<ClientSecret>,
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

/// What happens to a flow's client secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretChange {
    /// The stored secret stays, while the client id stays the same.
    Keep,
    /// The flow has no secret.
    Clear,
    /// The flow gets this secret.
    Set(ClientSecret),
}

/// A flow's own client id to set.
#[derive(Debug, Clone)]
pub struct FlowClientSpec {
    /// The flow.
    pub flow: Flow,
    /// The client id at the sign-in issuer. The sign-in's own client id clears the flow's.
    pub client_id: String,
    /// A fresh ID token of the sign-in issuer for the client id, not used before, which
    /// proves it at once. Without it a new client id is pending.
    pub id_token: Option<String>,
    /// What happens to the flow's client secret.
    pub secret: SecretChange,
}

/// A client id named with a new tenant or an administrator, pending until the named
/// administrator signs in with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedClient {
    /// The client id at the sign-in issuer.
    pub client_id: String,
    /// The installed-app client's secret, when it has one.
    pub secret: Option<ClientSecret>,
}

/// The flow client ids named with a new tenant or an administrator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamedClients {
    /// The device flow's client.
    pub device: Option<NamedClient>,
    /// The loopback flow's client.
    pub loopback: Option<NamedClient>,
}

impl NamedClients {
    /// The client named for `flow`.
    pub const fn get(&self, flow: Flow) -> Option<&NamedClient> {
        match flow {
            Flow::Device => self.device.as_ref(),
            Flow::Loopback => self.loopback.as_ref(),
        }
    }
}

/// What a flow change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowOutcome {
    /// The flow's client id is active: proven now, already held by the tenant, or the
    /// sign-in's own.
    Active,
    /// Only the secret changed; the state stays as it was.
    SecretChanged,
    /// The client id waits, until this unix time, for its proof.
    Pending {
        /// Expiry, unix seconds.
        until: i64,
    },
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
    /// tenant's previous client id is released. A new issuer clears both flow client ids,
    /// which are released too. The issuer's required claim changes as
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
        let now = self.now();
        let (url, client_id) = (spec.issuer, spec.client_id);
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                tx.issuer(&tenant, &url)?.ok_or_else(unregistered)?;
                proof.consume(tx, &tenant, now)?;
                tx.set_required_claim(&tenant, &url, issuer.required_claim.as_ref())?;
                let current = live_sign_in(tx, &tenant, now)?;
                let wanted = moved_sign_in(current.as_ref(), url, client_id);
                if current.as_ref() == Some(&wanted) {
                    return Ok(());
                }
                replace_sign_in(tx, &tenant, current.as_ref(), Some(&wanted), now)
            })
            .await
    }

    /// Clears the sign-in. Its client ids stay reserved for the tenant for
    /// [`AUDIENCE_RESERVATION_SECS`]. Needs `tenant:admin`.
    pub async fn clear_sign_in(&self, caller: &Caller) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        let now = self.now();
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                let current = tx.sign_in(&tenant)?;
                for pair in current.iter().flat_map(SignIn::accepted_pairs) {
                    release(tx, &tenant, &pair, Some(&tenant), now)?;
                }
                tx.set_sign_in(&tenant, None)
            })
            .await
    }

    /// Sets the device or loopback flow's own client id. With `id_token` it is proven at
    /// once and becomes an accepted audience; without, a new client id is pending for 24
    /// hours, bound to the caller's subject, and only that person's sign-in with it
    /// completes it, so only a person at the sign-in issuer may name one that way. The
    /// same client id again with only a secret change needs no proof. A pair another
    /// tenant holds or reserved is a conflict. The flow's previous client id is released
    /// unless another flow still uses it. Needs `tenant:admin`.
    pub async fn set_flow_client<V: IdentityVerifier>(
        &self,
        caller: &Caller,
        verifier: &V,
        spec: FlowClientSpec,
    ) -> Result<FlowOutcome> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        check_client_id(&tenant, &spec.client_id)?;
        if let SecretChange::Set(secret) = &spec.secret {
            check_secret(secret)?;
        }
        let principal = caller.principal;
        let (sign_in, issuer) = self
            .meta
            .read(move |tx| {
                let sign_in = tx.sign_in(&tenant)?.ok_or(Error::NotFound)?;
                let issuer = tx
                    .issuer(&tenant, &sign_in.issuer)?
                    .ok_or(Error::NotFound)?;
                Ok((sign_in, issuer))
            })
            .await?;
        if spec.client_id == sign_in.client_id {
            if matches!(spec.secret, SecretChange::Set(_)) {
                return Err(Error::bad_request(
                    "a flow that uses the sign-in's client id has no secret of its own",
                ));
            }
            self.clear_flow_client(caller, spec.flow).await?;
            return Ok(FlowOutcome::Active);
        }
        let proof = match &spec.id_token {
            Some(token) => Some(
                self.prove_pair(verifier, &issuer, &spec.client_id, token)
                    .await?,
            ),
            None => None,
        };
        let now = self.now();
        let url = issuer.url;
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                let current = live_sign_in(tx, &tenant, now)?.ok_or(Error::NotFound)?;
                if current.issuer != url {
                    return Err(Error::Conflict(Conflict::Exists));
                }
                let before = current.flow(spec.flow).cloned();
                let same_id = before
                    .as_ref()
                    .is_some_and(|own| own.client_id == spec.client_id);
                let secret = match spec.secret {
                    SecretChange::Keep if same_id => {
                        before.as_ref().and_then(|own| own.secret.clone())
                    }
                    SecretChange::Keep | SecretChange::Clear => None,
                    SecretChange::Set(secret) => Some(secret),
                };
                let pair = AudiencePair {
                    issuer: url.clone(),
                    audience: spec.client_id.clone(),
                };
                let (state, outcome) = if let Some(proof) = &proof {
                    proof.consume(tx, &tenant, now)?;
                    (FlowState::Active, FlowOutcome::Active)
                } else if let Some(own) = before.as_ref().filter(|_| same_id) {
                    (own.state.clone(), FlowOutcome::SecretChanged)
                } else if tx.audience_holder(&pair)? == Some(tenant) {
                    (FlowState::Active, FlowOutcome::Active)
                } else {
                    if !claimable(tx, &tenant, &pair, now)? {
                        return Err(Error::Conflict(Conflict::AudienceHeld));
                    }
                    let subject = naming_subject(tx, &tenant, &principal, &url)?;
                    let until = now + PENDING_CLIENT_SECS;
                    (
                        FlowState::Pending { subject, until },
                        FlowOutcome::Pending { until },
                    )
                };
                let mut wanted = current.clone();
                *wanted.flow_mut(spec.flow) = Some(FlowClient {
                    client_id: spec.client_id,
                    secret,
                    state,
                    set_at: now,
                });
                replace_sign_in(tx, &tenant, Some(&current), Some(&wanted), now)?;
                Ok(outcome)
            })
            .await
    }

    /// Clears the device or loopback flow's own client id: the flow uses the sign-in's
    /// client id again, and its own is released unless another flow still uses it. Needs
    /// `tenant:admin`.
    pub async fn clear_flow_client(&self, caller: &Caller, flow: Flow) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        let now = self.now();
        self.meta
            .transact_in(TxScope::Global, move |tx| {
                let current = live_sign_in(tx, &tenant, now)?.ok_or(Error::NotFound)?;
                let mut wanted = current.clone();
                *wanted.flow_mut(flow) = None;
                if wanted == current {
                    return Ok(());
                }
                replace_sign_in(tx, &tenant, Some(&current), Some(&wanted), now)
            })
            .await
    }

    /// The sign-in settings of an active tenant, for anyone; `NotFound` when the
    /// tenant is unknown, suspended or has no sign-in issuer, alike.
    pub async fn sign_in_config(&self, tenant: TenantId) -> Result<SignInConfig> {
        let now = self.now();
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
                Ok(Some((sign_in.live(now), required_claim)))
            })
            .await?
            .ok_or(Error::NotFound)?;
        let resolve = |flow| match sign_in.flow(flow) {
            Some(own) => FlowConfig {
                client_id: own.client_id.clone(),
                state: own.state.clone(),
                secret: own.secret.clone(),
            },
            None => FlowConfig {
                client_id: sign_in.client_id.clone(),
                state: FlowState::Active,
                secret: None,
            },
        };
        Ok(SignInConfig {
            tenant,
            device: resolve(Flow::Device),
            loopback: resolve(Flow::Loopback),
            issuer: sign_in.issuer,
            client_id: sign_in.client_id,
            required_claim,
        })
    }
}

fn unregistered() -> Error {
    Error::bad_request("the issuer is not registered for this tenant")
}

/// A client secret is 1 to 256 printable ASCII characters.
pub(crate) fn check_secret(secret: &ClientSecret) -> Result<()> {
    let value = secret.expose();
    let printable = !value.is_empty()
        && value.len() <= MAX_SECRET_BYTES
        && value.bytes().all(|b| b.is_ascii_graphic());
    if printable {
        Ok(())
    } else {
        Err(Error::bad_request(
            "a client secret is 1 to 256 printable ASCII characters",
        ))
    }
}

/// The tenant's sign-in without its expired pending flow client ids.
pub(crate) fn live_sign_in(tx: &dyn MetaTx, tenant: &TenantId, now: i64) -> Result<Option<SignIn>> {
    Ok(tx.sign_in(tenant)?.map(|found| found.live(now)))
}

/// The sign-in after the (issuer, client id) pair is set: the flow client ids stay while
/// the issuer stays, unless one is the new client id; a new issuer clears them.
pub(crate) fn moved_sign_in(current: Option<&SignIn>, issuer: String, client_id: String) -> SignIn {
    let mut wanted = SignIn::new(issuer, client_id);
    if let Some(current) = current.filter(|current| current.issuer == wanted.issuer) {
        for flow in Flow::ALL {
            let kept = current
                .flow(flow)
                .filter(|own| own.client_id != wanted.client_id)
                .cloned();
            *wanted.flow_mut(flow) = kept;
        }
    }
    wanted
}

/// The sign-in after clients are named with an administrator's proof: each named client id
/// is pending for `subject`, unless it is the flow's own client id already (it keeps its
/// state) or the sign-in's client id (the flow has no own one then).
pub(crate) fn with_named(
    mut sign_in: SignIn,
    named: &NamedClients,
    subject: &str,
    now: i64,
) -> SignIn {
    for flow in Flow::ALL {
        let Some(client) = named.get(flow) else {
            continue;
        };
        if client.client_id == sign_in.client_id {
            *sign_in.flow_mut(flow) = None;
            continue;
        }
        let state = match sign_in.flow_mut(flow).take() {
            Some(own) if own.client_id == client.client_id => own.state,
            _ => FlowState::Pending {
                subject: subject.to_owned(),
                until: now + PENDING_CLIENT_SECS,
            },
        };
        *sign_in.flow_mut(flow) = Some(FlowClient {
            client_id: client.client_id.clone(),
            secret: client.secret.clone(),
            state,
            set_at: now,
        });
    }
    sign_in
}

/// Checks the named clients of a new tenant or an administrator.
pub(crate) fn check_named(tenant: &TenantId, client_id: &str, named: &NamedClients) -> Result<()> {
    for flow in Flow::ALL {
        let Some(client) = named.get(flow) else {
            continue;
        };
        check_client_id(tenant, &client.client_id)?;
        if let Some(secret) = &client.secret {
            check_secret(secret)?;
            if client.client_id == client_id {
                return Err(Error::bad_request(
                    "a flow that uses the sign-in's client id has no secret of its own",
                ));
            }
        }
    }
    Ok(())
}

/// The subject that binds a pending client id: the caller's, when the caller is a person
/// who signs in at the sign-in issuer.
fn naming_subject(
    tx: &dyn MetaTx,
    tenant: &TenantId,
    principal: &crate::ids::PrincipalId,
    issuer: &str,
) -> Result<String> {
    tx.user(principal)?
        .filter(|user| {
            user.tenant == *tenant && user.issuer == issuer && user.disabled_at.is_none()
        })
        .map(|user| user.subject)
        .ok_or(Error::Forbidden(
            "only a person who signs in at the sign-in issuer names a client id without an ID \
             token; send id_token",
        ))
}

/// Writes `wanted` as the tenant's sign-in: claims each pair it accepts that `current` did
/// not, then releases into the reservation each pair `current` accepted that it does not.
pub(crate) fn replace_sign_in(
    tx: &mut dyn MetaTx,
    tenant: &TenantId,
    current: Option<&SignIn>,
    wanted: Option<&SignIn>,
    now: i64,
) -> Result<()> {
    let before = current.map(SignIn::accepted_pairs).unwrap_or_default();
    let after = wanted.map(SignIn::accepted_pairs).unwrap_or_default();
    for pair in after.iter().filter(|pair| !before.contains(pair)) {
        claim(tx, tenant, pair, now)?;
    }
    for pair in before.iter().filter(|pair| !after.contains(pair)) {
        release(tx, tenant, pair, Some(tenant), now)?;
    }
    tx.purge_audience_releases(now - AUDIENCE_RESERVATION_SECS)?;
    tx.set_sign_in(tenant, wanted)
}

/// Whether the tenant may claim the pair: no other tenant holds it or released it within
/// the reservation.
pub(crate) fn claimable(
    tx: &dyn MetaTx,
    tenant: &TenantId,
    pair: &AudiencePair,
    now: i64,
) -> Result<bool> {
    if pair.audience == default_audience(tenant) {
        return Ok(true);
    }
    if let Some(holder) = tx.audience_holder(pair)? {
        return Ok(holder == *tenant);
    }
    if let Some(release) = tx.audience_release(pair)? {
        let reserved = release.released_at > now - AUDIENCE_RESERVATION_SECS;
        if reserved && release.released_by != Some(*tenant) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Makes the tenant's issuer accept the pair, unless another tenant holds it or released it
/// within the reservation.
pub(crate) fn claim(
    tx: &mut dyn MetaTx,
    tenant: &TenantId,
    pair: &AudiencePair,
    now: i64,
) -> Result<()> {
    if pair.audience == default_audience(tenant) || tx.audience_holder(pair)? == Some(*tenant) {
        return Ok(());
    }
    if !claimable(tx, tenant, pair, now)? || !tx.insert_audience(tenant, pair)? {
        return Err(Error::Conflict(Conflict::AudienceHeld));
    }
    Ok(())
}

/// Releases a pair of the tenant into the reservation, kept for `released_by`.
pub(crate) fn release(
    tx: &mut dyn MetaTx,
    tenant: &TenantId,
    pair: &AudiencePair,
    released_by: Option<&TenantId>,
    now: i64,
) -> Result<()> {
    if pair.audience == default_audience(tenant) {
        return Ok(());
    }
    tx.release_audience(tenant, pair, released_by, now)?;
    Ok(())
}
