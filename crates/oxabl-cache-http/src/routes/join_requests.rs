//! `…/v1/caches/{cache}/join-requests`: devices asking to join the roster.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{empty, json_response, read_json};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::join::{JoinRequest, JoinState};
use oxabl_cache_core::ids::JoinRequestId;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRequest {
    descriptor: String,
    id_token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Listing {
    state: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    state: String,
}

fn state(text: &str) -> Result<JoinState, ApiError> {
    JoinState::parse(text)
        .ok_or_else(|| ApiError::bad_request("state is pending, approved or rejected"))
}

fn request_json(request: &JoinRequest) -> Value {
    json!({
        "id": request.id.to_string(),
        "principal": request.principal.to_string(),
        "label": request.label,
        "descriptor": request.descriptor,
        "id_token": request.id_token,
        "created_at": request.created_at,
        "state": request.state.name(),
        "decided_at": request.decided_at,
    })
}

pub(crate) async fn post<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let body: NewRequest = read_json(body).await?;
    let id = app
        .engine
        .file_join_request(
            &app.verifier,
            &auth.caller,
            cache,
            body.descriptor,
            body.id_token,
        )
        .await?;
    Ok(json_response(
        StatusCode::CREATED,
        &json!({"id": id.to_string(), "state": "pending"}),
    ))
}

pub(crate) async fn list<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
    Query(listing): Query<Listing>,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let wanted = state(listing.state.as_deref().unwrap_or("pending"))?;
    let requests = app
        .engine
        .list_join_requests(&auth.caller, cache, wanted)
        .await?;
    let requests: Vec<Value> = requests.iter().map(request_json).collect();
    Ok(json_response(
        StatusCode::OK,
        &json!({ "requests": requests }),
    ))
}

pub(crate) async fn decide<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path((cache, id)): Path<(String, String)>,
    body: Body,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let id: JoinRequestId = id
        .parse()
        .map_err(|_| ApiError::bad_request("a join request id is j_ and 26 base32 characters"))?;
    let body: Decision = read_json(body).await?;
    app.engine
        .decide_join_request(&auth.caller, cache, id, state(&body.state)?)
        .await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
