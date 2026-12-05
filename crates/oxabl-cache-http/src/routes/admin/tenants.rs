//! `GET|POST /admin/v1/tenants`, `GET|PATCH|DELETE /admin/v1/tenants/{t}`,
//! `PUT /admin/v1/tenants/{t}/quota`, `POST /admin/v1/tenants/{t}/tokens`.

use crate::app::{App, Backend};
use crate::audit;
use crate::auth::Operator;
use crate::error::ApiError;
use crate::json::{NamedClientsBody, RequiredClaimBody, empty, json_response, read_json};
use crate::path::tenant_id;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::admin_invite::{AdminBound, AdminVia};
use oxabl_cache_core::domain::tenant::{Tenant, TenantLimits, TenantStatus};
use oxabl_cache_core::time::DAY_SECS;
use oxabl_cache_core::usecases::{AdminProof, NamedClients, TenantSpec};
use oxabl_cache_core::{Conflict, Error};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTenant {
    name: String,
    hard_bytes: Option<u64>,
    egress_bytes: Option<u64>,
    rate: Option<u32>,
    burst: Option<u32>,
    admin: Option<FirstAdmin>,
}

/// The first administrator of a new tenant, proven by an ID token for the sign-in pair.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstAdmin {
    issuer: String,
    client_id: String,
    id_token: String,
    required_claim: Option<RequiredClaimBody>,
    clients: Option<NamedClientsBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quota {
    hard_bytes: Option<u64>,
    egress_bytes: Option<u64>,
    rate: u32,
    burst: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    status: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminToken {
    name: String,
    expires_in_days: Option<i64>,
}

fn tenant_json(tenant: &Tenant) -> Value {
    json!({
        "id": tenant.id.to_string(),
        "name": tenant.name,
        "status": match tenant.status {
            TenantStatus::Active => "active",
            TenantStatus::Suspended => "suspended",
        },
        "hard_bytes": tenant.hard_bytes,
        "egress_bytes": tenant.egress_bytes,
        "rate": tenant.rate,
        "burst": tenant.burst,
        "created_at": tenant.created_at,
        "suspended_at": tenant.suspended_at,
    })
}

pub(crate) async fn list<B: Backend>(
    State(app): State<Arc<App<B>>>,
    _operator: Operator,
) -> Result<Response, ApiError> {
    let tenants = app.engine.list_tenants().await?;
    let tenants: Vec<Value> = tenants.iter().map(tenant_json).collect();
    Ok(json_response(
        StatusCode::OK,
        &json!({ "tenants": tenants }),
    ))
}

pub(crate) async fn get<B: Backend>(
    State(app): State<Arc<App<B>>>,
    _operator: Operator,
    Path(tenant): Path<String>,
) -> Result<Response, ApiError> {
    let found = app.engine.get_tenant(tenant_id(&tenant)?).await?;
    Ok(json_response(StatusCode::OK, &tenant_json(&found)))
}

/// Creates a tenant. The name is the natural key: the identical request again is a 200.
/// With `admin`, the tenant is born with its first administrator and sign-in pair, and
/// `admin.clients` names pending device and loopback client ids; a scoped operator token
/// must name an administrator.
pub(crate) async fn create<B: Backend>(
    State(app): State<Arc<App<B>>>,
    operator: Operator,
    body: Body,
) -> Result<Response, ApiError> {
    let body: NewTenant = read_json(body).await?;
    let spec = TenantSpec {
        name: body.name.clone(),
        hard_bytes: body.hard_bytes,
        egress_bytes: body.egress_bytes,
        rate: body.rate.unwrap_or(app.defaults.rate),
        burst: body.burst.unwrap_or(app.defaults.burst),
    };
    let Some(admin) = body.admin else {
        operator.caller.require_unscoped()?;
        return create_bare(&app, spec).await;
    };
    let clients: NamedClients = admin.clients.map(Into::into).unwrap_or_default();
    let proof = AdminProof {
        issuer: admin.issuer,
        client_id: admin.client_id,
        id_token: admin.id_token,
        required_claim: admin.required_claim.map(Into::into),
        clients: clients.clone(),
    };
    let (tenant, admin) = app
        .engine
        .create_tenant_with_admin(&app.verifier, operator.caller.token, spec, proof)
        .await?;
    let status = match admin {
        Some(principal) => {
            audit::admin_bound_with_clients(
                &operator.ctx,
                &AdminBound {
                    tenant: tenant.id,
                    principal,
                    via: AdminVia::TenantCreation {
                        operator: operator.caller.token,
                    },
                },
                &clients,
            );
            StatusCode::CREATED
        }
        None => StatusCode::OK,
    };
    Ok(json_response(status, &tenant_json(&tenant)))
}

async fn create_bare<B: Backend>(app: &App<B>, spec: TenantSpec) -> Result<Response, ApiError> {
    match app.engine.create_tenant(spec.clone()).await {
        Ok(id) => {
            let created = app.engine.get_tenant(id).await?;
            Ok(json_response(StatusCode::CREATED, &tenant_json(&created)))
        }
        Err(Error::Conflict(Conflict::Exists)) => {
            let existing = app
                .engine
                .list_tenants()
                .await?
                .into_iter()
                .find(|tenant| tenant.name == spec.name)
                .ok_or(Error::Conflict(Conflict::Exists))?;
            let same = existing.hard_bytes == spec.hard_bytes
                && existing.egress_bytes == spec.egress_bytes
                && existing.rate == spec.rate
                && existing.burst == spec.burst;
            if same {
                Ok(json_response(StatusCode::OK, &tenant_json(&existing)))
            } else {
                Err(Error::Conflict(Conflict::Exists).into())
            }
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn patch<B: Backend>(
    State(app): State<Arc<App<B>>>,
    _operator: Operator,
    Path(tenant): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let tenant = tenant_id(&tenant)?;
    let body: Patch = read_json(body).await?;
    let status = match body.status.as_str() {
        "active" => TenantStatus::Active,
        "suspended" => TenantStatus::Suspended,
        _ => return Err(ApiError::bad_request("status is active or suspended")),
    };
    app.engine.set_tenant_status(tenant, status).await?;
    let found = app.engine.get_tenant(tenant).await?;
    Ok(json_response(StatusCode::OK, &tenant_json(&found)))
}

/// Deletes a tenant: 202 once it is tombstoned, the removal of its caches follows
/// asynchronously. A scoped token deletes only a tenant past the delete hold.
pub(crate) async fn delete<B: Backend>(
    State(app): State<Arc<App<B>>>,
    operator: Operator,
    Path(tenant): Path<String>,
) -> Result<Response, ApiError> {
    app.engine
        .delete_tenant(&operator.caller, tenant_id(&tenant)?)
        .await?;
    Ok(empty(StatusCode::ACCEPTED))
}

pub(crate) async fn quota<B: Backend>(
    State(app): State<Arc<App<B>>>,
    _operator: Operator,
    Path(tenant): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let tenant = tenant_id(&tenant)?;
    let body: Quota = read_json(body).await?;
    app.engine
        .set_tenant_limits(
            tenant,
            TenantLimits {
                hard_bytes: body.hard_bytes,
                egress_bytes: body.egress_bytes,
                rate: body.rate,
                burst: body.burst,
            },
        )
        .await?;
    let found = app.engine.get_tenant(tenant).await?;
    Ok(json_response(StatusCode::OK, &tenant_json(&found)))
}

pub(crate) async fn token<B: Backend>(
    State(app): State<Arc<App<B>>>,
    _operator: Operator,
    Path(tenant): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let tenant = tenant_id(&tenant)?;
    let body: AdminToken = read_json(body).await?;
    let created = app
        .engine
        .create_tenant_admin_token(
            tenant,
            body.name,
            body.expires_in_days
                .map(|days| days.saturating_mul(DAY_SECS)),
        )
        .await?;
    Ok(json_response(
        StatusCode::CREATED,
        &json!({
            "id": created.id.to_string(),
            "token": created.secret,
            "expires_at": created.expires_at,
        }),
    ))
}
