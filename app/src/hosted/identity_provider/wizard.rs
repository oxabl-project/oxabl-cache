//! `GET /orgs/{org}/identity-provider`, `POST /orgs/{org}/identity-provider/pair` and
//! `DELETE /orgs/{org}/identity-provider`: the wizard's page in each of its steps, the pair the
//! owner names, and a fresh start.

use laravel::inertia::{self, HttpResponse, props};
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use serde::Serialize;

use super::rules::{self, ClaimsPreview};
use super::{FlowIds, WIZARD_PATH, WizardPending, WizardProof, forget};
use crate::cache::{CacheClient, FlowState, Login, LoginConfig, Provisioning, TenantId};
use crate::hosted::organizations::Current;
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::sign_in::{Claims, with_connect_src};

pub const NOT_CONFIGURED: &str = "The hosted service is not set up to create tenants yet (it has no operator token with \
                                  the scopes tenants:read and tenants:write), so this wizard cannot finish. Everything \
                                  else works as before.";
const HAS_TENANT: &str = "This organization has its tenant already. Change its sign-in on the sign-in settings page.";

/// The addresses the registration at the identity provider needs, with this organization's values.
#[derive(Serialize)]
struct Registration {
    redirect_uri: String,
    web_origin: String,
}

#[derive(Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum Step {
    /// The organization has its tenant: its sign-in, and where to change it.
    Done {
        tenant: String,
        sign_in: Option<SignInPair>,
    },
    /// No operator token: provisioning cannot run.
    NotConfigured,
    /// Pick the identity provider and name the issuer and client id.
    Pair,
    /// Sign in once with the pair.
    Test {
        issuer: String,
        client_id: String,
        flows: FlowIds,
    },
    /// Who the token names, and its claims; confirm to create the tenant.
    Preview {
        issuer: String,
        client_id: String,
        flows: FlowIds,
        identity: crate::http::sign_in::Identity,
        claims: ClaimsPreview,
        needs_claim: bool,
        organization_claims: Vec<String>,
    },
}

/// The tenant's sign-in as `login-config` resolves it, and the `[login]` table that names it.
#[derive(Serialize)]
struct SignInPair {
    issuer: String,
    client_id: String,
    device: FlowView,
    loopback: FlowView,
    login_table: String,
}

/// A flow's client id, whether it is the flow's own, and whether the server accepts it yet.
#[derive(Serialize)]
struct FlowView {
    client_id: String,
    own: bool,
    state: FlowState,
}

impl SignInPair {
    fn of(config: &LoginConfig) -> Self {
        let flow = |client: Option<&crate::cache::LoginClient>| match client {
            Some(client) => FlowView {
                own: client.client_id != config.client_id,
                client_id: client.client_id.clone(),
                state: client.state,
            },
            None => FlowView {
                client_id: config.client_id.clone(),
                own: false,
                state: FlowState::Active,
            },
        };
        let clients = config.clients.as_ref();

        Self {
            issuer: config.issuer.clone(),
            client_id: config.client_id.clone(),
            device: flow(clients.map(|clients| &clients.device)),
            loopback: flow(clients.map(|clients| &clients.loopback)),
            login_table: Login::of(config).table(),
        }
    }
}

fn registration(current: &Current) -> Registration {
    let origin = laravel::config().app.url.trim_end_matches('/').to_owned();

    Registration {
        redirect_uri: format!("{origin}{}/sign-in/callback", current.organization.path()),
        web_origin: origin,
    }
}

/// The wizard's page. Its step comes from the organization and the session: a tenant, a proof
/// waiting, a test sign-in pending, or nothing yet. Only the test step reaches the identity
/// provider, so only it names the issuer and the token endpoint in `connect-src`, and it is
/// always a full page load.
pub async fn show(
    current: Current,
    session: Session,
    provisioning: Inject<Provisioning>,
    client: Inject<CacheClient>,
    request: Request,
) -> laravel::Result<Response> {
    let organization = &current.organization.public_id;
    let user_id = current.membership.user_id;
    let mut connect_src = Vec::new();
    let step = if let Some(tenant) = &current.organization.tenant_id {
        Step::Done {
            tenant: tenant.clone(),
            sign_in: sign_in_of(&client, tenant).await,
        }
    } else if provisioning.client().is_none() {
        Step::NotConfigured
    } else if let Some(proof) = WizardProof::peek(&session, organization, user_id) {
        let claims = Claims::object_of(&proof.id_token).unwrap_or_default();
        Step::Preview {
            needs_claim: proof.needs_claim(),
            organization_claims: rules::organization_claims(&claims),
            claims: ClaimsPreview::of(&claims),
            issuer: proof.issuer,
            client_id: proof.client_id,
            flows: proof.flows,
            identity: proof.identity,
        }
    } else if let Some(pending) = WizardPending::peek(&session, organization, user_id) {
        if request.header("x-inertia").is_some() {
            return Ok(Response::new(inertia::location(
                current.organization.path() + WIZARD_PATH,
            )?));
        }
        connect_src = pending.connect_src();
        Step::Test {
            issuer: pending.issuer,
            client_id: pending.client_id,
            flows: pending.flows,
        }
    } else {
        Step::Pair
    };

    let page = inertia::render(
        "IdentityProvider",
        props! {
            organization => props! { id => organization, name => &current.organization.name },
            registration => registration(&current),
            wizard => step,
        },
    );

    Ok(with_connect_src(Response::new(page), connect_src))
}

/// The tenant's sign-in pair and flow clients, which the server tells anyone who signs in.
async fn sign_in_of(client: &CacheClient, tenant: &str) -> Option<SignInPair> {
    let tenant: TenantId = tenant.parse().ok()?;
    match client.login_config(Some(&tenant)).await {
        Ok(config) => Some(SignInPair::of(&config)),
        Err(error) => {
            tracing::warn!(%error, "the tenant's sign-in could not be read for the wizard");
            None
        }
    }
}

#[laravel::input]
#[validate(authenticated)]
pub struct Pair {
    #[validate(required, max_length(2048))]
    pub issuer: String,
    #[validate(required, max_length(256))]
    pub client_id: String,
    /// The client id of `oxabl-cache login` when the provider needs another client for it.
    #[validate(max_length(256))]
    pub device_client_id: Option<String>,
    /// The client id of `oxabl-cache join` when the provider needs another client for it.
    #[validate(max_length(256))]
    pub loopback_client_id: Option<String>,
}

/// Takes the issuer, the client id and the flows' own client ids, checked as the cache server will
/// check them, and starts a pending test sign-in with them. The page then loads again, with the
/// issuer in its policy.
pub async fn store(
    current: Current,
    session: Session,
    provisioning: Inject<Provisioning>,
    Valid(pair): Valid<Pair>,
) -> laravel::Result<HttpResponse> {
    let page = current.organization.path() + WIZARD_PATH;
    if current.organization.tenant_id.is_some() {
        inertia::flash("notice", Notice::error(HAS_TENANT))?;
        return inertia::location(page);
    }
    if provisioning.client().is_none() {
        inertia::flash("notice", Notice::error(NOT_CONFIGURED))?;
        return inertia::location(page);
    }
    let issuer = pair.issuer.trim();
    let client_id = pair.client_id.trim();
    let mut refused = InvalidInput::new();
    if let Some(reason) = rules::issuer_refusal(issuer) {
        refused.add("issuer", reason);
    }
    if let Some(reason) = rules::client_id_refusal(client_id) {
        refused.add("client_id", reason);
    }
    let device = pair
        .device_client_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let loopback = pair
        .loopback_client_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    for (field, id) in [("device_client_id", device), ("loopback_client_id", loopback)] {
        if let Some(reason) = id.and_then(rules::client_id_refusal) {
            refused.add(field, reason);
        }
    }
    if !refused.errors().is_empty() {
        return Err(refused.into());
    }

    forget(&session);
    session.put(
        super::WIZARD_PENDING,
        WizardPending::new(
            &current.organization.public_id,
            current.membership.user_id,
            issuer.to_owned(),
            client_id.to_owned(),
            FlowIds::new(client_id, device, loopback),
        ),
    );

    inertia::location(page)
}

/// Drops the pending sign-in and the proof, so the owner can name another pair.
pub async fn destroy(current: Current, session: Session) -> laravel::Result<HttpResponse> {
    forget(&session);

    inertia::location(current.organization.path() + WIZARD_PATH)
}
