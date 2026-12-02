//! `GET /sign-in` and `POST /sign-in/start`: the sign-in page, and a pending sign-in for the
//! browser to take to the tenant's identity provider.

use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;
use serde_json::json;

use crate::cache::{CacheClient, LoginConfig, TenantId};
use crate::http::member::Member;
use crate::http::sign_in::{PENDING, Pending, with_connect_src};

/// How long the browser has to come back from the identity provider.
const PENDING_SECONDS: i64 = 10 * 60;
const RANDOM_CHARS: usize = 32;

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
}

/// The sign-in page. It reads the tenant's login configuration and changes nothing in the session.
pub async fn show(
    session: Session,
    client: Inject<CacheClient>,
    Query(query): Query<SignInQuery>,
) -> laravel::Result<Response> {
    if Member::is_signed_in(&session) && query.reason.is_none() {
        return Ok(Response::new(inertia::location("/caches")?));
    }
    let reason = query
        .reason
        .filter(|reason| matches!(reason.as_str(), "expired" | "signedout"));
    let tenant = match query.tenant.as_deref().map(str::parse::<TenantId>) {
        None => None,
        Some(Ok(tenant)) => Some(tenant),
        Some(Err(_)) => {
            let detail = "The tenant in the address is not a tenant id.";
            return Ok(page(State::Failed, None, reason, Some(detail), None));
        }
    };

    let response = match client.login_config(tenant.as_ref()).await {
        Ok(config) => {
            let issuer = issuer_origin(&config.issuer);
            return Ok(page(State::Ready, tenant.as_ref(), reason, None, issuer.as_deref()));
        }
        Err(error) if error.is_not_found() => page(State::NotSetUp, tenant.as_ref(), reason, None, None),
        Err(error) if error.status() == Some(400) && tenant.is_none() => {
            page(State::TenantNeeded, None, reason, None, None)
        }
        Err(error) => {
            tracing::warn!(%error, "the login configuration could not be read");
            let detail = "The cache server could not say how to sign in.";
            page(State::Failed, tenant.as_ref(), reason, Some(detail), None)
        }
    };

    Ok(response)
}

fn page(
    state: State,
    tenant: Option<&TenantId>,
    reason: Option<String>,
    detail: Option<&str>,
    issuer_origin: Option<&str>,
) -> Response {
    let page = inertia::render(
        "SignIn",
        props! { state => state, tenant => tenant, reason => reason, detail => detail },
    );

    with_connect_src(Response::new(page), issuer_origin)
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

/// Starts a sign-in: one pending sign-in per session, replaced by the next start.
pub async fn store(
    session: Session,
    client: Inject<CacheClient>,
    Valid(input): Valid<NewSignIn>,
) -> laravel::Result<Response> {
    let tenant_in_address = match input.tenant.as_deref().map(str::parse::<TenantId>) {
        None => None,
        Some(Ok(tenant)) => Some(tenant),
        Some(Err(_)) => {
            return Ok(refusal(
                StatusCode::UNPROCESSABLE_ENTITY,
                "The tenant is not a tenant id.",
            ));
        }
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
        expires_at: laravel::now().timestamp().as_second() + PENDING_SECONDS,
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

/// The origin of an issuer, for the page's `connect-src`: https, or http on this computer.
pub fn issuer_origin(issuer: &str) -> Option<String> {
    let url = laravel::http::client::reqwest::Url::parse(issuer).ok()?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && loopback);

    allowed.then(|| url.origin().ascii_serialization())
}
