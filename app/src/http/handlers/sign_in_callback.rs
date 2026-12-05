//! `GET /sign-in/callback` and `POST /sign-in/callback`: the identity provider sends the browser
//! back here, the browser trades the code for an ID token, and the app trades the ID token for a
//! cache session.

use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::json;

use crate::cache::{CacheClient, Error};
use crate::http::handlers::sign_in::refusal;
use crate::http::member::{Member, Place};
use crate::http::sign_in::{
    ID_TOKEN_CHARS_MAX, Pending, PendingProof, nonce_claim, origins, same_secret, with_connect_src,
};

const NOT_IN_PROGRESS: &str = "No sign-in is in progress in this tab, or it took too long. Start again.";
const WRONG_STATE: &str = "The sign-in answer does not match this tab's request (state). It was refused.";
const WRONG_NONCE: &str = "The ID token does not match this tab's request (nonce). It was refused.";
const NOT_ACCEPTED: &str = "The cache server did not accept the sign-in.";
const ALREADY_EXPIRED: &str = "The cache server issued a session that has already expired.";

/// The page the identity provider redirects to, for a sign-in, a tenant admin's proof of a new
/// pair and the hosted wizard's test sign-in alike, since the provider knows one redirect address.
/// It may reach the identity providers of the sign-ins in progress for this place (and, for the
/// wizard, this account); the session is left as it is.
pub async fn show(place: Place, session: Session, request: Request) -> Response {
    let pending = Pending::peek(&session, &place);
    let proof = PendingProof::peek(&session, &place);
    let mut reachable: Vec<String> = Vec::new();
    if let Some(pending) = &pending {
        reachable.push(pending.issuer.clone());
        reachable.extend(pending.connect_src.iter().cloned());
    }
    if let Some(proof) = proof {
        reachable.extend(proof.connect_src);
    }
    if place != Place::Root {
        reachable.extend(crate::hosted::identity_provider::callback_origins(&request, &session));
    }
    // An organization's sign-in starts again from its own address, which names no tenant.
    let tenant = pending
        .and_then(|pending| pending.tenant_in_address)
        .filter(|_| place == Place::Root);
    let page = inertia::render("SignInCallback", props! { tenant => tenant });

    with_connect_src(Response::new(page), origins(reachable.iter().map(String::as_str)))
}

#[laravel::input]
#[validate(anyone)]
pub struct Callback {
    #[validate(required, max_length(512))]
    pub state: String,
    #[validate(required, max_length(16384))]
    pub id_token: String,
}

/// Finishes the sign-in once: the pending sign-in leaves the session before any check. A sign-in
/// started for one organization finishes only at that organization's address, and only while
/// the tenant it started with is still the organization's.
pub async fn store(
    place: Place,
    session: Session,
    client: Inject<CacheClient>,
    Valid(input): Valid<Callback>,
) -> laravel::Result<Response> {
    debug_assert!(input.id_token.len() <= ID_TOKEN_CHARS_MAX);
    let Some(pending) = Pending::take(&session, &place) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NOT_IN_PROGRESS));
    };
    if let Place::Organization(org) = &place
        && org.tenant.as_ref() != Some(&pending.tenant)
    {
        return Ok(refusal(StatusCode::BAD_REQUEST, NOT_IN_PROGRESS));
    }
    if !same_secret(&input.state, &pending.state) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_STATE));
    }
    if !nonce_claim(&input.id_token).is_some_and(|nonce| same_secret(&nonce, &pending.nonce)) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_NONCE));
    }

    let exchanged = match client
        .exchange(pending.tenant_in_address.as_ref(), &input.id_token)
        .await
    {
        Ok(exchanged) => exchanged,
        Err(error) => {
            if !matches!(error, Error::Unauthenticated) {
                tracing::warn!(%error, "the cache server could not exchange an ID token");
            }
            return Ok(refusal(StatusCode::BAD_REQUEST, NOT_ACCEPTED));
        }
    };
    let expires_at = i64::try_from(exchanged.expires_at).unwrap_or(i64::MAX);
    if expires_at <= laravel::now().timestamp().as_second() {
        return Ok(refusal(StatusCode::BAD_REQUEST, ALREADY_EXPIRED));
    }

    Member::start(
        &session,
        &place,
        &exchanged.token,
        pending.tenant,
        pending.tenant_in_address,
        expires_at,
    )?;

    let location = match place {
        Place::Root => Member::take_return_to(&session, place.path("/caches")),
        Place::Organization(_) => place.path("/caches"),
    };

    Ok(Json(json!({ "location": location })).into_response())
}
