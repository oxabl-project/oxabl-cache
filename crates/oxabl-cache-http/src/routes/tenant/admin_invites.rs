//! `GET|POST /v1/tenant/admin-invites`, `DELETE /v1/tenant/admin-invites/{id}`:
//! invitations to become a tenant administrator.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{empty, json_response, read_json};
use crate::path::invite_id;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::admin_invite::AdminInvite;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewInvite {
    expires_in_hours: Option<u32>,
}

fn invite_json(invite: &AdminInvite) -> Value {
    json!({
        "id": invite.id.to_string(),
        "created_by": invite.created_by.to_string(),
        "created_at": invite.created_at,
        "expires_at": invite.expires_at,
    })
}

pub(crate) async fn list<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
) -> Result<Response, ApiError> {
    let invites = app.engine.list_admin_invites(&auth.caller).await?;
    let invites: Vec<Value> = invites.iter().map(invite_json).collect();
    Ok(json_response(
        StatusCode::OK,
        &json!({ "invites": invites }),
    ))
}

/// Creates an invitation: 201 with its text under `invite`, shown this once.
pub(crate) async fn create<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    body: Body,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let body: NewInvite = read_json(body).await?;
    let created = app
        .engine
        .create_admin_invite(&auth.caller, body.expires_in_hours)
        .await?;
    let mut reply = invite_json(&created.invite);
    reply["invite"] = Value::from(created.text);
    Ok(json_response(StatusCode::CREATED, &reply))
}

pub(crate) async fn revoke<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    app.engine
        .revoke_admin_invite(&auth.caller, invite_id(&id)?)
        .await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
