//! `GET /v1/auth/login-config`: what a browser needs to start a sign-in.

use crate::app::{App, Backend};
use crate::error::ApiError;
use crate::json::json_response;
use crate::path::tenant_id;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// The scopes the dashboard asks the issuer for.
const SCOPES: [&str; 3] = ["openid", "profile", "email"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoginQuery {
    tenant: String,
}

/// Needs no credential. An unknown tenant and one without sign-in both answer 404.
pub(crate) async fn get<B: Backend>(
    State(app): State<Arc<App<B>>>,
    Query(query): Query<LoginQuery>,
) -> Result<Response, ApiError> {
    let config = app.engine.sign_in_config(tenant_id(&query.tenant)?).await?;
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "tenant": config.tenant.to_string(),
            "issuer": config.issuer,
            "client_id": config.client_id,
            "scopes": SCOPES,
        }),
    ))
}
