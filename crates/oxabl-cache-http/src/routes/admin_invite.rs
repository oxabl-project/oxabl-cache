//! `POST /v1/auth/admin-invite`: a person redeems an invitation to become a tenant
//! administrator with a fresh ID token of the tenant's sign-in.

use crate::app::{App, Backend};
use crate::audit;
use crate::ctx::RequestCtx;
use crate::error::ApiError;
use crate::json::{json_response, read_json};
use axum::Extension;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redemption {
    tenant: Option<String>,
    invite: String,
    id_token: String,
}

/// Needs no credential: the invitation and the ID token are the proof. 201 with the
/// principal when the person is new to the tenant, 200 when they were a user already.
pub(crate) async fn redeem<B: Backend>(
    State(app): State<Arc<App<B>>>,
    Extension(ctx): Extension<RequestCtx>,
    body: Body,
) -> Result<Response, ApiError> {
    let body: Redemption = read_json(body).await?;
    let tenant = match &body.tenant {
        Some(text) => text
            .parse()
            .map_err(|_| ApiError::bad_request("tenant is t_ and 26 base32 characters"))?,
        None => app
            .engine
            .single_tenant()
            .ok_or_else(|| ApiError::bad_request("tenant is required"))?,
    };
    let redeemed = app
        .engine
        .redeem_admin_invite(&app.verifier, tenant, &body.invite, &body.id_token)
        .await?;
    audit::admin_bound(&ctx, &redeemed.bound);
    let status = if redeemed.new_user {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok(json_response(
        status,
        &json!({ "principal": redeemed.bound.principal.to_string() }),
    ))
}
