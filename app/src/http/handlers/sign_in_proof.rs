//! `POST /settings/sign-in/proof` and `DELETE /settings/sign-in/proof`: a tenant admin checks a new
//! issuer and client id by signing in with them once, and may drop the check before it is used.

use laravel::inertia::HttpResponse;
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;

use crate::cache::{CacheClient, Error};
use crate::http::handlers::sign_in::{RANDOM_CHARS, refusal};
use crate::http::handlers::sign_in_settings::{NEEDS_TENANT_ADMIN, Notice, back_to_settings};
use crate::http::member::{Member, refused};
use crate::http::sign_in::{PENDING_PROOF, PENDING_SECONDS, PROOF, PendingProof, login_origins, origins};

/// The scopes of the check: enough for the token to name the person who signs in.
const SCOPES: [&str; 3] = ["openid", "profile", "email"];
const CLIENT_ID_BYTES_MAX: usize = 256;

#[laravel::input]
#[validate(anyone)]
pub struct NewProof {
    #[validate(required, max_length(2048))]
    pub issuer: String,
    #[validate(required, max_length(256))]
    pub client_id: String,
}

#[derive(Serialize)]
struct Started<'a> {
    state: &'a str,
    nonce: &'a str,
    issuer: &'a str,
    client_id: &'a str,
    scopes: [&'a str; 3],
}

/// Starts a check of a pair: one per session, replaced by the next start. The issuer must be one
/// the tenant registered, as the server requires for the pair.
pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    Valid(input): Valid<NewProof>,
) -> laravel::Result<Response> {
    let printable = !input.client_id.is_empty()
        && input.client_id.len() <= CLIENT_ID_BYTES_MAX
        && input.client_id.bytes().all(|byte| byte.is_ascii_graphic());
    if !printable {
        return Ok(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "A client id is 1 to 256 printable ASCII characters, without spaces.",
        ));
    }
    let (issuers, login) = task::join!(client.issuers(&member.token), client.login_config(Some(&member.tenant)),);
    let issuers = match issuers {
        Ok(issuers) => issuers,
        Err(error) if error.is_forbidden() => return Ok(refusal(StatusCode::FORBIDDEN, NEEDS_TENANT_ADMIN)),
        Err(Error::Unauthenticated) => return Err(refused(Error::Unauthenticated)),
        Err(error) => {
            tracing::warn!(%error, "the issuers could not be read for a sign-in check");
            return Ok(refusal(
                StatusCode::BAD_GATEWAY,
                "The cache server could not list the tenant's issuers.",
            ));
        }
    };
    if !issuers.iter().any(|issuer| issuer.issuer == input.issuer) {
        return Ok(refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "That issuer is not registered for this tenant.",
        ));
    }

    // The server names the token endpoint and key set of its current sign-in issuer only.
    let mut reachable = vec![input.issuer.clone()];
    if let Some(login) = login.ok().filter(|login| login.issuer == input.issuer) {
        reachable.extend(login_origins(&login));
    }
    let connect_src = origins(reachable.iter().map(String::as_str));
    let pending = PendingProof {
        state: laravel::str::random(RANDOM_CHARS),
        nonce: laravel::str::random(RANDOM_CHARS),
        issuer: input.issuer,
        client_id: input.client_id,
        connect_src,
        expires_at: laravel::now().timestamp().as_second() + PENDING_SECONDS,
    };
    session.put(PENDING_PROOF, &pending);

    Ok(Json(Started {
        state: &pending.state,
        nonce: &pending.nonce,
        issuer: &pending.issuer,
        client_id: &pending.client_id,
        scopes: SCOPES,
    })
    .into_response())
}

/// Drops the check and its proof. Nothing changes on the server.
pub async fn destroy(Authenticated(_member): Authenticated<Member>, session: Session) -> laravel::Result<HttpResponse> {
    session.forget(PENDING_PROOF);
    session.forget(PROOF);

    back_to_settings(Notice::ok("The check is cancelled. The sign-in pair did not change."))
}
