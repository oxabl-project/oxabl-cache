//! `…/v1/caches/{cache}/webhooks`: a cache's customer webhooks, for its administrators.

use crate::app::{App, Backend};
use crate::auth::Authed;
use crate::error::ApiError;
use crate::json::{empty, json_response, read_json};
use crate::path::webhook_id;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use oxabl_cache_core::domain::event::EventKind;
use oxabl_cache_core::domain::webhook::{WEBHOOK_KINDS, Webhook};
use oxabl_cache_core::usecases::WebhookSpec;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewWebhook {
    url: String,
    events: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    enabled: bool,
}

/// A webhook as listed: the URL's host only, since the path or query of a receiver's URL
/// often holds a credential, and never the secret.
fn webhook_json(hook: &Webhook) -> Value {
    let events: Vec<&str> = hook.events.iter().map(|kind| kind.name()).collect();
    let state = &hook.state;
    json!({
        "id": hook.id.to_string(),
        "host": hook.host(),
        "events": events,
        "created_by": hook.created_by.to_string(),
        "created_at": hook.created_at,
        "last_attempt_at": state.last_attempt_at,
        "last_status": state.last_status,
        "failures": state.failures,
        "disabled_at": state.disabled_at,
    })
}

fn kinds(names: Option<Vec<String>>) -> Result<Option<Vec<EventKind>>, ApiError> {
    let Some(names) = names else {
        return Ok(None);
    };
    let mut kinds = Vec::new();
    for name in names {
        let kind = EventKind::parse(&name)
            .filter(|kind| WEBHOOK_KINDS.contains(kind))
            .ok_or_else(|| {
                ApiError::bad_request(
                    "events are join_request.created, quota.warning and quota.full",
                )
            })?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    Ok(Some(kinds))
}

pub(crate) async fn list<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let hooks = app.engine.list_webhooks(&auth.caller, cache).await?;
    let hooks: Vec<Value> = hooks.iter().map(webhook_json).collect();
    Ok(json_response(StatusCode::OK, &json!({ "webhooks": hooks })))
}

/// Adds a webhook: 201 with its full URL and its `secret`, shown this once.
pub(crate) async fn create<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path(cache): Path<String>,
    body: Body,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let body: NewWebhook = read_json(body).await?;
    let spec = WebhookSpec {
        url: body.url,
        events: kinds(body.events)?,
    };
    let hook = app
        .engine
        .add_webhook(&auth.caller, cache, spec, |url| app.vet_webhook_url(url))
        .await?;
    let mut reply = webhook_json(&hook);
    reply["url"] = Value::from(hook.url.clone());
    reply["secret"] = Value::from(hook.secret.clone());
    Ok(json_response(StatusCode::CREATED, &reply))
}

/// `{"enabled": true}` enables a disabled webhook again.
pub(crate) async fn patch<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path((cache, id)): Path<(String, String)>,
    body: Body,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let id = webhook_id(&id)?;
    let body: Change = read_json(body).await?;
    if !body.enabled {
        return Err(ApiError::bad_request(
            "enabled is true; delete a webhook to stop it",
        ));
    }
    let hook = app.engine.enable_webhook(&auth.caller, cache, id).await?;
    Ok(json_response(StatusCode::OK, &webhook_json(&hook)))
}

pub(crate) async fn delete<B: Backend>(
    State(app): State<Arc<App<B>>>,
    auth: Authed,
    Path((cache, id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let cache = auth.cache(&cache)?;
    let id = webhook_id(&id)?;
    app.engine.delete_webhook(&auth.caller, cache, id).await?;
    Ok(empty(StatusCode::NO_CONTENT))
}
