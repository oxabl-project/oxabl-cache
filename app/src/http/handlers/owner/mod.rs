//! `/caches/{cache}/owner/*`: the JSON routes of the owner worker. Each relays one call of the
//! cache server with the member's session token; the server decides what the member may do. The
//! join request list with its ID tokens reaches the worker only through these routes, never a
//! page or a prop.

pub mod join_request_state;
pub mod join_requests;
pub mod owner_keys;
pub mod roster;
pub mod vault;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use laravel::prelude::*;
use serde_json::json;

use crate::cache::{self, CacheId};
use crate::http::member::refused;

/// The `{cache}` of the route, by name, since an organization's address has `{org}` before it.
#[derive(serde::Deserialize)]
pub struct CacheAddress {
    pub cache: String,
}

/// The cache of the address; a text that is no cache id is the app's 404.
pub(crate) fn cache_of(address: &str) -> laravel::Result<CacheId> {
    address.parse().map_err(|_| laravel::abort(404))
}

/// The routes answer the owner worker's `fetch`, which asks for JSON. A browser that opens one as
/// a page gets nothing from it.
pub(crate) fn for_worker(request: &Request) -> Option<Response> {
    (!request.wants_json()).then(|| {
        message(
            StatusCode::NOT_ACCEPTABLE,
            "This address answers the owner module only.",
        )
    })
}

pub(crate) fn message(status: StatusCode, text: &str) -> Response {
    (status, Json(json!({ "message": text }))).into_response()
}

/// The server's refusal, with its status and words, for the worker to show. A 401 ends the
/// member's session; a call that never got an answer is a 502.
pub(crate) fn relay(error: cache::Error) -> laravel::Result<Response> {
    match error {
        cache::Error::Unauthenticated => Err(refused(error)),
        cache::Error::Refused(refusal) => {
            let status = StatusCode::from_u16(refusal.status).unwrap_or(StatusCode::BAD_GATEWAY);
            Ok((
                status,
                Json(json!({ "message": refusal.message, "reason": refusal.reason })),
            )
                .into_response())
        }
        other => {
            tracing::warn!(error = %other, "an owner call did not reach the cache server");
            Ok(message(StatusCode::BAD_GATEWAY, &other.to_string()))
        }
    }
}

/// Bytes the worker sent as padded base64, at most `bytes_max` of them.
pub(crate) fn bytes_of(text: &str, bytes_max: usize) -> Option<Vec<u8>> {
    STANDARD
        .decode(text)
        .ok()
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= bytes_max)
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}
