//! `GET /sign-in` and `POST /sign-in/start`: the sign-in page, and a pending sign-in for the
//! browser to take to the tenant's identity provider.

use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;
use serde_json::json;

use crate::cache::{CacheClient, LoginConfig, TenantId};
use crate::http::handlers::owner_scope::OWNER_SCOPE_REASON;
use crate::http::member::{Member, Place};
use crate::http::sign_in::{PENDING, PENDING_SECONDS, Pending, login_origins, with_connect_src};

pub const RANDOM_CHARS: usize = 32;

#[laravel::query]
pub struct SignInQuery {
    pub tenant: Option<String>,
    pub reason: Option<String>,
}

/// What the page shows. It answers `200` in each state: the state is in the props.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Ready,
    NotSetUp,
    TenantNeeded,
    Failed,
    /// The hosted service: the organization has no tenant yet, because nobody has set up its
    /// identity provider.
    NoTenant,
}

const NO_TENANT: &str = "This organization's identity provider is not set up yet.";

/// The sign-in page. It reads the tenant's login configuration and changes nothing in the session.
/// In an organization the tenant is the organization's, and a tenant in the address is ignored.
pub async fn show(
    place: Place,
    session: Session,
    client: Inject<CacheClient>,
    Query(query): Query<SignInQuery>,
) -> laravel::Result<Response> {
    if Member::is_signed_in(&session, &place) && query.reason.is_none() {
        return Ok(Response::new(inertia::location(place.path("/caches"))?));
    }
    // `owner_scope` says the session holds scopes it was not opened with: only the session says so.
    let reason = query.reason.filter(|reason| match reason.as_str() {
        "expired" | "signedout" | "reauthenticate" | "tenant_admin" => true,
        OWNER_SCOPE_REASON => Member::sign_in_explained_by(&session).as_deref() == Some(OWNER_SCOPE_REASON),
        _ => false,
    });
    let tenant = match &place {
        Place::Organization(org) => match &org.tenant {
            Some(tenant) => Some(tenant.clone()),
            None => return Ok(page(State::NoTenant, None, reason, None, Vec::new())),
        },
        Place::Root => match query.tenant.as_deref().map(str::parse::<TenantId>) {
            None => None,
            Some(Ok(tenant)) => Some(tenant),
            Some(Err(_)) => {
                let detail = "The tenant in the address is not a tenant id.";
                return Ok(page(State::Failed, None, reason, Some(detail), Vec::new()));
            }
        },
    };
    let shown_tenant = tenant.as_ref().filter(|_| place == Place::Root);

    let response = match client.login_config(tenant.as_ref()).await {
        Ok(config) => {
            return Ok(page(State::Ready, shown_tenant, reason, None, login_origins(&config)));
        }
        Err(error) if error.is_not_found() => page(State::NotSetUp, shown_tenant, reason, None, Vec::new()),
        Err(error) if error.status() == Some(400) && tenant.is_none() => {
            page(State::TenantNeeded, None, reason, None, Vec::new())
        }
        Err(error) => {
            tracing::warn!(%error, "the login configuration could not be read");
            let detail = "The cache server could not say how to sign in.";
            page(State::Failed, shown_tenant, reason, Some(detail), Vec::new())
        }
    };

    Ok(response)
}

fn page(
    state: State,
    tenant: Option<&TenantId>,
    reason: Option<String>,
    detail: Option<&str>,
    connect_src: Vec<String>,
) -> Response {
    let page = inertia::render(
        "SignIn",
        props! { state => state, tenant => tenant, reason => reason, detail => detail },
    );

    with_connect_src(Response::new(page), connect_src)
}

#[laravel::input]
#[validate(anyone)]
pub struct NewSignIn {
    #[validate(max_length(64))]
    pub tenant: Option<String>,
}

/// What the browser needs to go to the identity provider. The app keeps `state` and `nonce` too,
/// and checks them when the browser comes back.
#[derive(Serialize)]
struct Started<'a> {
    state: &'a str,
    nonce: &'a str,
    issuer: &'a str,
    client_id: &'a str,
    scopes: &'a [String],
}

/// Starts a sign-in: one pending sign-in per session, replaced by the next start. In an
/// organization the tenant is the organization's, and a tenant in the request is ignored.
pub async fn store(
    place: Place,
    session: Session,
    client: Inject<CacheClient>,
    Valid(input): Valid<NewSignIn>,
) -> laravel::Result<Response> {
    let tenant_in_address = match &place {
        Place::Organization(org) => match &org.tenant {
            Some(tenant) => Some(tenant.clone()),
            None => return Ok(refusal(StatusCode::CONFLICT, NO_TENANT)),
        },
        Place::Root => match input.tenant.as_deref().map(str::parse::<TenantId>) {
            None => None,
            Some(Ok(tenant)) => Some(tenant),
            Some(Err(_)) => {
                return Ok(refusal(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "The tenant is not a tenant id.",
                ));
            }
        },
    };
    let config: LoginConfig = match client.login_config(tenant_in_address.as_ref()).await {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(%error, "the login configuration could not be read");
            return Ok(refusal(
                StatusCode::BAD_GATEWAY,
                "The cache server could not say how to sign in.",
            ));
        }
    };

    let pending = Pending {
        state: laravel::str::random(RANDOM_CHARS),
        nonce: laravel::str::random(RANDOM_CHARS),
        tenant: config.tenant.clone(),
        tenant_in_address,
        issuer: config.issuer.clone(),
        client_id: config.client_id.clone(),
        connect_src: login_origins(&config),
        expires_at: laravel::now().timestamp().as_second() + PENDING_SECONDS,
        organization: place.organization().map(str::to_owned),
    };
    session.put(PENDING, &pending);

    Ok(Json(Started {
        state: &pending.state,
        nonce: &pending.nonce,
        issuer: &config.issuer,
        client_id: &config.client_id,
        scopes: &config.scopes,
    })
    .into_response())
}

/// A refusal the sign-in script shows as it is.
pub fn refusal(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}
