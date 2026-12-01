use laravel::prelude::*;
use oxabl_cache_core::{Conflict, Error};
use serde_json::json;

/// The protocol's error envelope (docs/protocol.md, "Error envelope") for an error of the core.
pub fn render(error: &Error) -> Response {
    let (status, code, retryable) = match error {
        Error::Unauthenticated => (StatusCode::UNAUTHORIZED, "unauthenticated", false),
        Error::Forbidden(_) => (StatusCode::FORBIDDEN, "forbidden", false),
        Error::TenantSuspended => (StatusCode::FORBIDDEN, "tenant_suspended", false),
        Error::QuotaExceeded => (StatusCode::FORBIDDEN, "quota_exceeded", false),
        Error::NotFound => (StatusCode::NOT_FOUND, "not_found", false),
        Error::Conflict(_) => (StatusCode::CONFLICT, "conflict", false),
        Error::PreconditionFailed => (StatusCode::PRECONDITION_FAILED, "precondition_failed", false),
        Error::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request", false),
        Error::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "too_large", false),
        Error::RateLimited { .. } => (StatusCode::TOO_MANY_REQUESTS, "rate_limited", true),
        Error::Fenced | Error::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable", true),
        Error::NotConfigured(_) => (StatusCode::NOT_IMPLEMENTED, "not_configured", false),
        Error::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal", true),
    };
    let mut body = json!({ "error": { "code": code, "message": message(error), "retryable": retryable } });
    if let Error::Conflict(kind) = error {
        body["error"]["reason"] = json!(reason(*kind));
    }

    (status, Json(body)).into_response()
}

fn message(error: &Error) -> String {
    match error {
        Error::Unauthenticated => "unauthenticated".to_owned(),
        Error::Forbidden(why) => (*why).to_owned(),
        Error::BadRequest(why) => why.clone(),
        Error::Internal(_) => "internal error".to_owned(),
        Error::Fenced | Error::Unavailable(_) => "the service is temporarily unavailable".to_owned(),
        other => other.to_string(),
    }
}

fn reason(kind: Conflict) -> &'static str {
    match kind {
        Conflict::Exists => "exists",
        Conflict::PackClosed => "pack_closed",
        Conflict::PackChanged => "pack_changed",
        Conflict::PackIncomplete => "pack_incomplete",
        Conflict::LastOperatorToken => "last_operator_token",
        Conflict::VaultVersion { .. } => "vault_version",
    }
}
