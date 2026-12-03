//! `…/v1/tenant/access-policies` and `…/v1/tenant/sign-in`: how people sign in.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{
    RequiredClaimBody, empty, json_response, parse_scopes, present, read_json,
    required_claim_change, scope_names,
};
use crate::path::cache_id;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::oidc::AccessPolicy;
use oxabl_cache_core::domain::scope::Grant;
use oxabl_cache_core::usecases::{AccessPolicySpec, SignInSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrantBody {
    cache: String,
    scopes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccessPolicy {
    name: String,
    issuer: String,
    claim: String,
    value: String,
    grants: Vec<GrantBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyName {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInBody {
    issuer: String,
    client_id: String,
    id_token: String,
    #[serde(default, deserialize_with = "present")]
    required_claim: Option<Option<RequiredClaimBody>>,
}

fn access_policy_json(policy: &AccessPolicy) -> Value {
    let grants: Vec<Value> = policy
        .grants
        .iter()
        .map(|grant| {
            json!({
                "cache": grant.cache.map(|cache| cache.to_string()),
                "scopes": scope_names(grant.scopes),
            })
        })
        .collect();
    json!({
        "name": policy.name,
        "issuer": policy.issuer,
        "claim": policy.condition.claim,
        "grants": grants,
        "created_at": policy.created_at,
    })
}

pub(crate) async fn list_policies<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
) -> Result<Response, ApiError> {
    let policies = app.engine.list_access_policies(&auth.caller).await?;
    let policies: Vec<Value> = policies.iter().map(access_policy_json).collect();
    Ok(json_response(
        StatusCode::OK,
        &json!({ "policies": policies }),
    ))
}

/// Creates an access policy. The name is the natural key: the identical policy again
/// is a 200, a different one of the same name a 409.
pub(crate) async fn add_policy<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    body: Body,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let body: NewAccessPolicy = read_json(body).await?;
    let grants = body
        .grants
        .iter()
        .map(|grant| {
            Ok(Grant {
                cache: Some(cache_id(&grant.cache)?),
                scopes: parse_scopes(&grant.scopes)?,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let created = app
        .engine
        .create_access_policy(
            &auth.caller,
            AccessPolicySpec {
                name: body.name.clone(),
                issuer: body.issuer,
                claim: body.claim,
                value: body.value,
                grants,
            },
        )
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok(json_response(status, &json!({ "name": body.name })))
}

pub(crate) async fn delete_policy<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    body: Body,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let body: PolicyName = read_json(body).await?;
    app.engine
        .remove_access_policy(&auth.caller, body.name)
        .await?;
    Ok(empty(StatusCode::NO_CONTENT))
}

pub(crate) async fn get_sign_in<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let config = app.engine.sign_in_config(auth.caller.tenant).await?;
    Ok(json_response(
        StatusCode::OK,
        &json!({
            "issuer": config.issuer,
            "client_id": config.client_id,
            "required_claim": config.required_claim.map(|claim| json!({"claim": claim})),
        }),
    ))
}

/// Sets the sign-in issuer and client id; `id_token` is a fresh ID token of the issuer
/// for that client id, which proves the tenant owns the registration. `required_claim`
/// sets the issuer's required claim, `null` clears it, and without it the stored one
/// stays; the token must carry the claim that results.
pub(crate) async fn put_sign_in<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    body: Body,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let body: SignInBody = read_json(body).await?;
    let spec = SignInSpec {
        issuer: body.issuer,
        client_id: body.client_id,
        id_token: body.id_token,
        required_claim: required_claim_change(body.required_claim),
    };
    app.engine
        .set_sign_in(&auth.caller, &app.verifier, spec)
        .await?;
    Ok(empty(StatusCode::NO_CONTENT))
}

pub(crate) async fn delete_sign_in<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
) -> Result<Response, ApiError> {
    app.engine.clear_sign_in(&auth.caller).await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
