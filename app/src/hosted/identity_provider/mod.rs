//! The identity provider wizard: an organization's owner names the issuer and the client id of
//! the registration made at the identity provider, signs in with them once, checks who the token
//! names, and gets the organization's tenant, created with that proof.
//!
//! The wizard keeps two things in the person's session, each bound to one organization and one
//! account, each for ten minutes: the pending test sign-in (`state`, `nonce`, the pair, and the
//! origin of the token endpoint the browser read), taken once when the browser comes back; and
//! the proof that came back, taken once when the owner confirms.

pub mod rules;
pub mod sign_in;
pub mod tenant;
pub mod wizard;

use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::accounts::recent;
use super::organizations::Current;
use crate::http::sign_in::{Identity, PENDING_SECONDS};
use crate::models::OrganizationPolicy;

/// The session key of the pending test sign-in.
pub const WIZARD_PENDING: &str = "idp_wizard_sign_in";
/// The session key of the proof that waits for the owner's confirmation.
pub const WIZARD_PROOF: &str = "idp_wizard_proof";
/// The wizard's page, under the organization.
pub const WIZARD_PATH: &str = "/identity-provider";

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// The device and loopback flows' own client ids the owner named with the pair, each `None` when
/// the flow uses `client_id`. They hold no secret: the confirm step takes the secrets and keeps them
/// nowhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowIds {
    pub device: Option<String>,
    pub loopback: Option<String>,
}

impl FlowIds {
    /// The flow ids that differ from `client_id`; the server stores the same id as no own id.
    pub fn new(client_id: &str, device: Option<&str>, loopback: Option<&str>) -> Self {
        let own = |id: Option<&str>| id.filter(|id| !id.is_empty() && *id != client_id).map(str::to_owned);

        Self {
            device: own(device),
            loopback: own(loopback),
        }
    }
}

/// The wizard's test sign-in in progress.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizardPending {
    pub organization: String,
    pub user_id: i64,
    pub issuer: String,
    pub client_id: String,
    #[serde(default)]
    pub flows: FlowIds,
    pub state: String,
    pub nonce: String,
    /// The origin of the token endpoint the browser read in the issuer's discovery document;
    /// `None` until the sign-in starts.
    pub token_endpoint_origin: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
}

impl WizardPending {
    pub fn new(organization: &str, user_id: i64, issuer: String, client_id: String, flows: FlowIds) -> Self {
        Self {
            organization: organization.to_owned(),
            user_id,
            issuer,
            client_id,
            flows,
            state: laravel::str::random(crate::http::handlers::sign_in::RANDOM_CHARS),
            nonce: laravel::str::random(crate::http::handlers::sign_in::RANDOM_CHARS),
            token_endpoint_origin: None,
            expires_at: now() + PENDING_SECONDS,
        }
    }

    fn belongs_to(&self, organization: &str, user_id: i64) -> bool {
        self.organization == organization && self.user_id == user_id && self.expires_at > now()
    }

    /// Takes the pending sign-in out of the session, or `None` when there is none, it is too old,
    /// or it is another organization's or another account's.
    pub fn take(session: &Session, organization: &str, user_id: i64) -> Option<Self> {
        session
            .pull::<Self>(WIZARD_PENDING)
            .filter(|pending| pending.belongs_to(organization, user_id))
    }

    /// The pending sign-in of this organization and account, left in place.
    pub fn peek(session: &Session, organization: &str, user_id: i64) -> Option<Self> {
        session
            .get::<Self>(WIZARD_PENDING)
            .filter(|pending| pending.belongs_to(organization, user_id))
    }

    /// The origins the browser reaches for this sign-in: the issuer's, for its discovery
    /// document, and the token endpoint's, once the browser has read it.
    pub fn connect_src(&self) -> Vec<String> {
        let mut origins: Vec<String> = rules::issuer_origin(&self.issuer).into_iter().collect();
        if let Some(token) = &self.token_endpoint_origin
            && !origins.contains(token)
        {
            origins.push(token.clone());
        }

        origins
    }
}

/// The ID token the test sign-in brought back, until the owner confirms or cancels. It goes only
/// to the cache server, never into a page or a log.
#[derive(Clone, Serialize, Deserialize)]
pub struct WizardProof {
    pub organization: String,
    pub user_id: i64,
    pub issuer: String,
    pub client_id: String,
    #[serde(default)]
    pub flows: FlowIds,
    pub id_token: String,
    pub identity: Identity,
    /// The server asked for a required claim, though the app did not know the issuer as shared.
    #[serde(default)]
    pub needs_claim: bool,
    /// Unix seconds: the server refuses a proof older than ten minutes anyway.
    pub expires_at: i64,
}

impl std::fmt::Debug for WizardProof {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WizardProof")
            .field("organization", &self.organization)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("flows", &self.flows)
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl WizardProof {
    fn belongs_to(&self, organization: &str, user_id: i64) -> bool {
        self.organization == organization && self.user_id == user_id && self.expires_at > now()
    }

    pub fn take(session: &Session, organization: &str, user_id: i64) -> Option<Self> {
        session
            .pull::<Self>(WIZARD_PROOF)
            .filter(|proof| proof.belongs_to(organization, user_id))
    }

    pub fn peek(session: &Session, organization: &str, user_id: i64) -> Option<Self> {
        session
            .get::<Self>(WIZARD_PROOF)
            .filter(|proof| proof.belongs_to(organization, user_id))
    }

    /// Whether the tenant needs a required claim for this issuer.
    pub fn needs_claim(&self) -> bool {
        self.needs_claim || rules::is_shared(&self.issuer)
    }
}

/// Forgets the wizard's pending sign-in and proof.
pub fn forget(session: &Session) {
    session.forget(WIZARD_PENDING);
    session.forget(WIZARD_PROOF);
}

/// What the organization's callback page may reach for a wizard sign-in in progress.
pub fn callback_origins(request: &Request, session: &Session) -> Vec<String> {
    let Some(current) = request.extension::<Current>() else {
        return Vec::new();
    };

    WizardPending::peek(session, &current.organization.public_id, current.membership.user_id)
        .map(|pending| pending.connect_src())
        .unwrap_or_default()
}

const OWNER_ONLY: &str = "Only an owner of the organization sets up its identity provider.";
const CONFIRM_AGAIN: &str = "Confirm your password again, then start the test sign-in again: the confirmation lasts ten \
                             minutes.";

/// The wizard's guard: the organization's owner, after a recent re-authentication. Anyone else in
/// the organization gets 403. A page asked for without a recent confirmation goes through
/// `/confirm-password` and comes back; a JSON call from the sign-in script gets a 403 that says so.
#[middleware]
pub async fn owner_recently_confirmed(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(current) = request.extension::<Current>().cloned() else {
        return Err(laravel::abort(404));
    };
    if !current.membership.can(OrganizationPolicy::set_up_sign_in, ()).await? {
        return Err(laravel::abort_with(403, OWNER_ONLY));
    }
    let user: Option<crate::models::User> = request.user().await?;
    let session = request.session()?;
    if user.is_some_and(|user| recent::is_recent(session, &user)) {
        return Ok(next.run(request).await);
    }
    if request.wants_json() {
        return Ok(crate::http::handlers::sign_in::refusal(
            StatusCode::FORBIDDEN,
            CONFIRM_AGAIN,
        ));
    }

    Ok(recent::ask_for_confirmation(&request))
}
