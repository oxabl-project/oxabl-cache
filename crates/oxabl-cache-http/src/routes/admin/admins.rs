//! `POST /admin/v1/tenants/{t}/admins`: a human administrator of a tenant, named by an
//! unscoped operator (headless bootstrap and lockout recovery).

use crate::app::{App, Backend};
use crate::audit;
use crate::auth::Operator;
use crate::error::ApiError;
use crate::json::{NamedClientsBody, RequiredClaimBody, json_response, read_json};
use crate::path::tenant_id;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::admin_invite::{AdminBound, AdminVia};
use oxabl_cache_core::usecases::{AdminProof, NamedClients};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// Either `subject`, or `client_id` with an `id_token` that proves the pair and names
/// the subject, the issuer's `required_claim` when it gets one, and `clients`: device and
/// loopback client ids, pending until that subject signs in with each.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Admin {
    issuer: String,
    subject: Option<String>,
    client_id: Option<String>,
    id_token: Option<String>,
    required_claim: Option<RequiredClaimBody>,
    clients: Option<NamedClientsBody>,
}

/// Binds a `tenant:admin` user: 201 when new, 200 when the same subject already is the
/// tenant's administrator.
pub(crate) async fn post<B: Backend>(
    State(app): State<Arc<App<B>>>,
    operator: Operator,
    Path(tenant): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    operator.caller.require_unscoped()?;
    let tenant = tenant_id(&tenant)?;
    let body: Admin = read_json(body).await?;
    let clients: NamedClients = body.clients.map(Into::into).unwrap_or_default();
    let named = clients != NamedClients::default();
    let form = (
        body.subject,
        body.client_id,
        body.id_token,
        body.required_claim,
    );
    let (id, created) = match form {
        (Some(subject), None, None, None) if !named => {
            app.engine
                .bootstrap_tenant_admin(
                    &app.verifier,
                    operator.caller.token,
                    tenant,
                    body.issuer,
                    subject,
                )
                .await?
        }
        (None, Some(client_id), Some(id_token), required_claim) => {
            let proof = AdminProof {
                issuer: body.issuer,
                client_id,
                id_token,
                required_claim: required_claim.map(Into::into),
                clients: clients.clone(),
            };
            app.engine
                .bootstrap_tenant_admin_with_proof(
                    &app.verifier,
                    operator.caller.token,
                    tenant,
                    proof,
                )
                .await?
        }
        _ => {
            return Err(ApiError::bad_request(
                "name the administrator by subject, or by client_id and id_token \
                 (with required_claim when the issuer needs one, and clients)",
            ));
        }
    };
    let status = if created {
        audit::admin_bound_with_clients(
            &operator.ctx,
            &AdminBound {
                tenant,
                principal: id,
                via: AdminVia::Operator {
                    operator: operator.caller.token,
                },
            },
            &clients,
        );
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok(json_response(status, &json!({ "id": id.to_string() })))
}
