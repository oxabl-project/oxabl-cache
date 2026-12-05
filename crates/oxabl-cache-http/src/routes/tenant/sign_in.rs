//! `…/v1/tenant/access-policies` and `…/v1/tenant/sign-in`: how people sign in.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{
    RequiredClaimBody, empty, json_response, parse_scopes, present, read_json,
    required_claim_change, scope_names,
};
use crate::log::{Level, emit};
use crate::path::cache_id;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::oidc::{AccessPolicy, ClientSecret, Flow, FlowState};
use oxabl_cache_core::domain::scope::Grant;
use oxabl_cache_core::usecases::{
    AccessPolicySpec, FlowClientSpec, FlowConfig, FlowOutcome, SecretChange, SignInConfig,
    SignInSpec,
};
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
            "required_claim": config.required_claim.as_ref().map(|claim| json!({"claim": claim})),
            "clients": clients_json(&config, Shown::Settings),
        }),
    ))
}

/// Who reads the flow clients: anyone before a sign-in, or a tenant administrator.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shown {
    /// `GET /v1/auth/login-config`: each flow's secret, which `login` and `join` need.
    LoginConfig,
    /// `GET /v1/tenant/sign-in`: the expiry of a pending id and whether a secret is set,
    /// never the secret.
    Settings,
}

/// The client of each flow, resolved: a flow without its own client id uses the sign-in's.
pub(crate) fn clients_json(config: &SignInConfig, shown: Shown) -> Value {
    let flow = |resolved: &FlowConfig| {
        let mut entry = json!({
            "client_id": resolved.client_id,
            "state": resolved.state.name(),
        });
        match shown {
            Shown::LoginConfig => {
                if let Some(secret) = &resolved.secret {
                    entry["client_secret"] = json!(secret.expose());
                }
            }
            Shown::Settings => {
                entry["pending_until"] = match resolved.state {
                    FlowState::Pending { until, .. } => json!(until),
                    _ => Value::Null,
                };
                entry["secret_set"] = json!(resolved.secret.is_some());
            }
        }
        entry
    };
    json!({
        "browser": {"client_id": config.client_id},
        "device": flow(&config.device),
        "loopback": flow(&config.loopback),
    })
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FlowClientBody {
    client_id: String,
    id_token: Option<String>,
    #[serde(default, deserialize_with = "present")]
    client_secret: Option<Option<String>>,
}

fn flow_of(text: &str) -> Result<Flow, ApiError> {
    Flow::parse(text).ok_or_else(|| ApiError::bad_request("the flow is device or loopback"))
}

/// Writes the `sign_in_client_changed` audit line: the flow, its client id and whether a
/// secret is set, never the secret.
fn audit_flow(auth: &Authed, flow: Flow, client_id: Option<&str>, secret_set: Option<bool>) {
    emit(
        Level::Warn,
        "sign_in_client_changed",
        vec![
            ("request_id", Value::from(auth.ctx.id.as_str())),
            ("tenant", Value::from(auth.caller.tenant.to_string())),
            ("principal", Value::from(auth.caller.principal.to_string())),
            ("flow", Value::from(flow.name())),
            ("client_id", client_id.map_or(Value::Null, Value::from)),
            ("secret_set", secret_set.map_or(Value::Null, Value::from)),
        ],
    );
}

/// Sets the device or loopback flow's own client id: 204 when proven by `id_token` (or
/// only its secret changed), 202 `{state, pending_until}` when it waits for the naming
/// person's first sign-in with it.
pub(crate) async fn put_flow_client<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(flow): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let flow = flow_of(&flow)?;
    let body: FlowClientBody = read_json(body).await?;
    let secret = match body.client_secret {
        None => SecretChange::Keep,
        Some(None) => SecretChange::Clear,
        Some(Some(value)) => SecretChange::Set(ClientSecret::new(value)),
    };
    let spec = FlowClientSpec {
        flow,
        client_id: body.client_id.clone(),
        id_token: body.id_token,
        secret,
    };
    let outcome = app
        .engine
        .set_flow_client(&auth.caller, &app.verifier, spec)
        .await?;
    let config = app.engine.sign_in_config(auth.caller.tenant).await.ok();
    let secret_set = config.as_ref().map(|config| match flow {
        Flow::Device => config.device.secret.is_some(),
        Flow::Loopback => config.loopback.secret.is_some(),
    });
    audit_flow(&auth, flow, Some(&body.client_id), secret_set);
    Ok(match outcome {
        FlowOutcome::Pending { until } => json_response(
            StatusCode::ACCEPTED,
            &json!({"state": "pending", "pending_until": until}),
        ),
        FlowOutcome::Active | FlowOutcome::SecretChanged => empty(StatusCode::NO_CONTENT),
    })
}

/// Clears the flow's own client id: the flow uses the sign-in's again. 204.
pub(crate) async fn delete_flow_client<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(flow): Path<String>,
) -> Result<Response, ApiError> {
    auth.caller.require_tenant_admin()?;
    let flow = flow_of(&flow)?;
    app.engine.clear_flow_client(&auth.caller, flow).await?;
    audit_flow(&auth, flow, None, Some(false));
    Ok(empty(StatusCode::NO_CONTENT))
}
