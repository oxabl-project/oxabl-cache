//! `GET /v1/auth/login-config`: what a browser, `login` or `join` needs to start a sign-in.

use crate::app::{App, Backend};
use crate::error::ApiError;
use crate::json::json_response;
use crate::path::tenant_id;
use crate::routes::tenant::sign_in::{Shown, clients_json};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::ports::IdentityVerifier;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// The scopes the dashboard asks the issuer for.
const SCOPES: [&str; 3] = ["openid", "profile", "email"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LoginQuery {
    tenant: Option<String>,
}

/// Needs no credential. An unknown tenant and one without sign-in both answer 404. Each
/// flow's client secret is in `clients`, since `login` and `join` run before a session
/// exists: only an installed-app client's secret, which its IdP documents as public, is
/// ever stored.
/// Without `tenant`, a single-tenant installation answers for its tenant and a
/// multi-tenant one with 400. The origins of
/// the issuer's token endpoint and key set come from its discovery document, through the
/// verifier's guarded and cached fetch, and are `null` when it cannot be had.
pub(crate) async fn get<B: Backend>(
    State(app): State<Arc<App<B>>>,
    Query(query): Query<LoginQuery>,
) -> Result<Response, ApiError> {
    let tenant = match &query.tenant {
        Some(text) => tenant_id(text)?,
        None => app
            .engine
            .single_tenant()
            .ok_or_else(|| ApiError::bad_request("tenant is required"))?,
    };
    let config = app.engine.sign_in_config(tenant).await?;
    let origins = app.verifier.issuer_origins(&config.issuer).await;
    let (token_endpoint, jwks_uri) =
        origins.map_or((None, None), |found| (found.token_endpoint, found.jwks_uri));
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "tenant": config.tenant.to_string(),
            "issuer": config.issuer,
            "client_id": config.client_id,
            "scopes": SCOPES,
            "token_endpoint_origin": token_endpoint,
            "jwks_uri_origin": jwks_uri,
            "clients": clients_json(&config, Shown::LoginConfig),
        }),
    ))
}
