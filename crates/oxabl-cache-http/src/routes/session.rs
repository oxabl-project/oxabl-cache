//! `POST /v1/auth/oidc` and `DELETE /v1/auth/session`.

use crate::app::{App, Backend};
use crate::auth::bearer;
use crate::error::ApiError;
use crate::json::{empty, json_response, read_json};
use crate::log::{Level, emit};
use crate::routes::tenant::tokens::grants_json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use oxabl_cache_core::Error;
use oxabl_cache_core::usecases::{HELD_ELSEWHERE, OTHER_SUBJECT};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OidcBody {
    tenant: Option<String>,
    id_token: String,
}

/// Exchanges an identity token for a session. Every refusal is the same 401, so a
/// caller learns nothing about which check failed; a token that proves a pending flow
/// client id but completes nothing writes a `sign_in_client_not_completed` line for the
/// operator.
pub(crate) async fn oidc<B: Backend>(
    State(app): State<Arc<App<B>>>,
    body: Body,
) -> Result<Response, ApiError> {
    let body: OidcBody = read_json(body).await?;
    let tenant = match &body.tenant {
        Some(text) => text
            .parse()
            .map_err(|_| ApiError::bad_request("tenant is t_ and 26 base32 characters"))?,
        None => app
            .engine
            .single_tenant()
            .ok_or_else(|| ApiError::bad_request("tenant is required"))?,
    };
    let count = |result: &str| {
        app.metrics
            .inc("oxabl_cache_oidc_exchanges_total", &[("result", result)], 1);
    };
    match app
        .engine
        .exchange_identity(&app.verifier, tenant, &body.id_token)
        .await
    {
        Ok(exchanged) => {
            count("accepted");
            Ok(json_response(
                StatusCode::OK,
                &json!({
                    "token": exchanged.session.secret,
                    "expires_at": exchanged.session.expires_at,
                    "grants": grants_json(&exchanged.grants),
                }),
            ))
        }
        Err(Error::Unavailable(detail)) => {
            count("unavailable");
            Err(Error::Unavailable(detail).into())
        }
        Err(Error::TenantSuspended) => {
            count("rejected");
            Err(Error::TenantSuspended.into())
        }
        Err(error) => {
            count("rejected");
            if let Error::Forbidden(why) = error
                && (why == OTHER_SUBJECT || why == HELD_ELSEWHERE)
            {
                emit(
                    Level::Warn,
                    "sign_in_client_not_completed",
                    vec![
                        ("tenant", Value::from(tenant.to_string())),
                        ("reason", Value::from(why)),
                    ],
                );
            }
            Err(Error::Unauthenticated.into())
        }
    }
}

pub(crate) async fn revoke<B: Backend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    app.engine.revoke_session(bearer(&headers)?).await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
