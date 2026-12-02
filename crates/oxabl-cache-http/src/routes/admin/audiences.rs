//! `POST /admin/v1/audiences/release`: takes a disputed (issuer, audience) pair away from
//! the suspended tenant that holds it.

use crate::app::{App, Backend};
use crate::auth::Operator;
use crate::error::ApiError;
use crate::json::{empty, read_json};
use crate::log::{Level, emit};
use crate::path::tenant_id;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::oidc::AudiencePair;
use oxabl_cache_core::usecases::AudienceDispute;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    tenant: String,
    issuer: String,
    audience: String,
    skip_reservation: bool,
}

/// Releases the pair and writes an audit line: 204.
pub(crate) async fn release<B: Backend>(
    State(app): State<Arc<App<B>>>,
    operator: Operator,
    body: Body,
) -> Result<Response, ApiError> {
    let body: Release = read_json(body).await?;
    let tenant = tenant_id(&body.tenant)?;
    let dispute = AudienceDispute {
        tenant,
        pair: AudiencePair {
            issuer: body.issuer.clone(),
            audience: body.audience.clone(),
        },
        skip_reservation: body.skip_reservation,
    };
    app.engine.release_disputed_audience(dispute).await?;
    emit(
        Level::Warn,
        "audience_released",
        vec![
            ("request_id", Value::from(operator.ctx.id.as_str())),
            (
                "operator_token",
                Value::from(operator.caller.token.to_string()),
            ),
            ("tenant", Value::from(tenant.to_string())),
            ("issuer", Value::from(body.issuer)),
            ("audience", Value::from(body.audience)),
            ("skip_reservation", Value::from(body.skip_reservation)),
        ],
    );
    Ok(empty(StatusCode::NO_CONTENT))
}
