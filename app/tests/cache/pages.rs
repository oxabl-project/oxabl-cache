//! What the page tests share: a fake server that gives recorded answers, and a signed-in member.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::recorded::{Recorded, SERVER, context};

/// The session secret the server issued in the recording of `POST /v1/auth/oidc`.
pub const ISSUED_TOKEN: &str = "oxs_recorded_session_placeholder";

/// A fake server that gives each recorded answer to its call and refuses any other.
pub fn serve(recordings: &[Recorded]) -> HttpFake {
    recordings
        .iter()
        .fold(client::fake(), |fake, recorded| {
            fake.with(&recorded.url(), recorded.response())
        })
        .prevent_stray_requests()
}

/// A fake server that answers `path` with `response` and refuses any other call.
pub fn answer(path: &str, response: FakeResponse) -> HttpFake {
    client::fake()
        .with(&format!("{SERVER}{path}"), response)
        .prevent_stray_requests()
}

/// The protocol's error envelope with `status` and `code`.
pub fn refusal(status: u16, code: &str) -> FakeResponse {
    client::response()
        .status(status)
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&json!({"error": {"code": code, "message": code, "retryable": false}})).expect("JSON"))
}

/// An ID token as the identity provider would sign it, with `nonce`. The app never checks its
/// signature: the server does.
pub fn id_token(nonce: &str) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256","typ":"JWT"}"#);
    let claims = json!({"iss": "https://idp.test/people", "sub": "ada", "nonce": nonce});
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("JSON"));

    format!("{header}.{claims}.c2lnbmF0dXJl")
}

/// A member's session in the app, valid for an hour, for the recording's tenant.
pub fn member_session(token: &str) -> Value {
    json!({"member": {
        "token": token,
        "tenant": context().tenant,
        "tenant_in_address": context().tenant,
        "expires_at": laravel::now().timestamp().as_second() + 3600,
        "signed_in_at": laravel::now().timestamp().as_second(),
    }})
}

/// The asset version of the current build, which an Inertia visit sends so the app does not
/// answer with a full reload; empty when nothing is built.
pub async fn inertia_version(app: &Application) -> String {
    let page = app.get("/").await.text();

    page.split_once("\"version\":\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(version, _)| version.to_owned())
        .unwrap_or_default()
}
