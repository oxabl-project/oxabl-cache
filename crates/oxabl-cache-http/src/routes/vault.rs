//! `…/v1/caches/{cache}/vault`: a principal's own sealed owner vault.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{empty, json_response, read_json};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    version: u64,
    vault: String,
}

pub(crate) async fn get<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let vault = app.engine.get_vault(&auth.caller, cache).await?;
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "version": vault.version,
            "vault": STANDARD.encode(&vault.blob),
            "updated_at": vault.updated_at,
        }),
    ))
}

pub(crate) async fn put<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let body: Put = read_json(body).await?;
    let blob = STANDARD
        .decode(&body.vault)
        .map_err(|_| ApiError::bad_request("vault is standard padded base64"))?;
    let updated_at = app
        .engine
        .put_vault(&auth.caller, cache, body.version, blob)
        .await?;
    Ok(json_response(
        StatusCode::OK,
        &json!({"version": body.version, "updated_at": updated_at}),
    ))
}

pub(crate) async fn delete<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    app.engine.delete_vault(&auth.caller, cache).await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
