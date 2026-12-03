//! `POST /settings/sign-in/proof/token`: the browser comes back from a check of a new pair with an
//! ID token. The app keeps it as the proof for the pair until the admin confirms; it never
//! becomes a session.

use laravel::prelude::*;
use serde_json::json;

use crate::http::handlers::sign_in::refusal;
use crate::http::handlers::sign_in_callback::Callback;
use crate::http::handlers::sign_in_settings::SETTINGS_PATH;
use crate::http::member::Member;
use crate::http::sign_in::{Claims, ID_TOKEN_CHARS_MAX, PROOF, PendingProof, Proof, nonce_claim, same_secret};

const NOT_IN_PROGRESS: &str = "No check of a sign-in pair is in progress in this tab, or it took too long. Start again from the sign-in settings.";
const WRONG_STATE: &str = "The answer does not match this tab's check (state). It was refused.";
const WRONG_NONCE: &str = "The ID token does not match this tab's check (nonce). It was refused.";
const NO_SUBJECT: &str = "The ID token names no subject. It was refused.";

/// Takes the proof once: the pending check leaves the session before any test.
pub async fn store(
    Authenticated(member): Authenticated<Member>,
    session: Session,
    Valid(input): Valid<Callback>,
) -> laravel::Result<Response> {
    debug_assert!(input.id_token.len() <= ID_TOKEN_CHARS_MAX);
    let Some(pending) = PendingProof::take(&session, &member.place) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NOT_IN_PROGRESS));
    };
    if !same_secret(&input.state, &pending.state) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_STATE));
    }
    if !nonce_claim(&input.id_token).is_some_and(|nonce| same_secret(&nonce, &pending.nonce)) {
        return Ok(refusal(StatusCode::BAD_REQUEST, WRONG_NONCE));
    }
    let Some(identity) = Claims::of(&input.id_token).and_then(Claims::identity) else {
        return Ok(refusal(StatusCode::BAD_REQUEST, NO_SUBJECT));
    };

    session.put(
        PROOF,
        Proof {
            issuer: pending.issuer,
            client_id: pending.client_id,
            id_token: input.id_token,
            identity,
            expires_at: pending.expires_at,
            organization: pending.organization,
        },
    );

    Ok(Json(json!({ "location": member.place.path(SETTINGS_PATH) })).into_response())
}
