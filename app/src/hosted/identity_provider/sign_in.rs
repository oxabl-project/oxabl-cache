//! `POST /orgs/{org}/identity-provider/start` and `POST /orgs/{org}/identity-provider/token`: the
//! wizard's test sign-in, which runs as the member's sign-in does (discovery and PKCE in the
//! browser, `prompt=login`) and whose ID token becomes the proof for the new tenant, never a
//! session.

use laravel::prelude::*;
use serde::Serialize;
use serde_json::json;

use super::rules;
use super::{WIZARD_PATH, WIZARD_PENDING, WIZARD_PROOF, WizardPending, WizardProof};
use crate::hosted::organizations::Current;
use crate::http::handlers::sign_in::{RANDOM_CHARS, refusal};
use crate::http::handlers::sign_in_callback::Callback;
use crate::http::sign_in::{Claims, ID_TOKEN_CHARS_MAX, PENDING_SECONDS, nonce_claim, same_secret};

/// The scopes of the test: enough for the token to name the person who signs in.
const SCOPES: [&str; 3] = ["openid", "profile", "email"];

const NOT_IN_PROGRESS: &str =
    "No test sign-in is in progress in this tab, or it took longer than ten minutes. Start it again from the wizard.";
const BAD_TOKEN_ENDPOINT: &str = "The identity provider's token endpoint is not an https address on port 443, so this \
                                  service cannot use it.";
const WRONG_STATE: &str = "The answer does not match this tab's test sign-in (state). It was refused.";
const WRONG_NONCE: &str = "The ID token does not match this tab's test sign-in (nonce). It was refused.";
const NO_SUBJECT: &str = "The ID token names no subject. It was refused.";

#[laravel::input]
#[validate(authenticated)]
pub struct Start {
    #[validate(required, max_length(2048))]
    pub token_endpoint: String,
}

#[derive(Serialize)]
struct Started<'a> {
    state: &'a str,
    nonce: &'a str,
    issuer: &'a str,
    client_id: &'a str,
    scopes: [&'a str; 3],
}

/// Starts the test sign-in: the browser read the issuer's discovery document and names its token
/// endpoint, whose origin the callback page's policy then allows. A new `state` and `nonce` each
/// time, so only the last start can finish.
pub async fn start(current: Current, session: Session, Valid(input): Valid<Start>) -> laravel::Result<Response> {
    let organization = &current.organization.public_id;
    let Some(mut pending) = WizardPending::take(&session, organization, current.membership.user_id) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NOT_IN_PROGRESS));
    };
    let Some(token_endpoint) = rules::token_endpoint_origin(&input.token_endpoint) else {
        session.put(WIZARD_PENDING, &pending);
        return Ok(refusal(StatusCode::UNPROCESSABLE_ENTITY, BAD_TOKEN_ENDPOINT));
    };
    pending.token_endpoint_origin = Some(token_endpoint);
    pending.state = laravel::str::random(RANDOM_CHARS);
    pending.nonce = laravel::str::random(RANDOM_CHARS);
    pending.expires_at = laravel::now().timestamp().as_second() + PENDING_SECONDS;
    session.put(WIZARD_PENDING, &pending);

    Ok(Json(Started {
        state: &pending.state,
        nonce: &pending.nonce,
        issuer: &pending.issuer,
        client_id: &pending.client_id,
        scopes: SCOPES,
    })
    .into_response())
}

/// Takes the test sign-in's ID token once: the pending sign-in leaves the session before any
/// check. The token waits in the session as the proof until the owner confirms.
pub async fn token(current: Current, session: Session, Valid(input): Valid<Callback>) -> laravel::Result<Response> {
    debug_assert!(input.id_token.len() <= ID_TOKEN_CHARS_MAX);
    let organization = &current.organization.public_id;
    let Some(pending) = WizardPending::take(&session, organization, current.membership.user_id) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NOT_IN_PROGRESS));
    };
    if pending.token_endpoint_origin.is_none() || !same_secret(&input.state, &pending.state) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_STATE));
    }
    if !nonce_claim(&input.id_token).is_some_and(|nonce| same_secret(&nonce, &pending.nonce)) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_NONCE));
    }
    let Some(identity) = Claims::of(&input.id_token).and_then(Claims::identity) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NO_SUBJECT));
    };

    session.put(
        WIZARD_PROOF,
        WizardProof {
            organization: pending.organization,
            user_id: pending.user_id,
            issuer: pending.issuer,
            client_id: pending.client_id,
            flows: pending.flows,
            id_token: input.id_token,
            identity,
            needs_claim: false,
            expires_at: laravel::now().timestamp().as_second() + PENDING_SECONDS,
        },
    );

    Ok(Json(json!({ "location": current.organization.path() + WIZARD_PATH })).into_response())
}
