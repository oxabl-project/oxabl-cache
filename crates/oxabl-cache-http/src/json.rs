//! JSON request and response helpers.

use crate::body::read_limited;
use crate::error::ApiError;
use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use oxabl_cache_core::domain::oidc::{ClientSecret, Issuer};
use oxabl_cache_core::domain::scope::{Scope, ScopeSet};
use oxabl_cache_core::usecases::{NamedClient, NamedClients, RequiredClaim, RequiredClaimChange};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// The size limit of JSON bodies.
pub(crate) const JSON_BODY_BYTES: usize = 1024 * 1024;

/// Parses a JSON body; an unknown field is a 400.
pub(crate) async fn read_json<T: DeserializeOwned>(body: Body) -> Result<T, ApiError> {
    let bytes = read_limited(body, JSON_BODY_BYTES).await?;
    serde_json::from_slice(&bytes)
        .map_err(|error| ApiError::bad_request(format!("malformed JSON body: {error}")))
}

/// A JSON response.
pub(crate) fn json_response(status: StatusCode, value: &Value) -> Response {
    let mut response = Response::new(Body::from(value.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// An empty response of the given status.
pub(crate) fn empty(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
}

/// The protocol names of a scope set.
pub(crate) fn scope_names(scopes: ScopeSet) -> Value {
    let names: Vec<&str> = [
        Scope::Read,
        Scope::WritePersonal,
        Scope::WriteTrusted,
        Scope::CacheAdmin,
        Scope::TenantAdmin,
    ]
    .into_iter()
    .filter(|scope| scopes.contains(*scope))
    .map(Scope::name)
    .collect();
    json!(names)
}

/// Parses scope names; an unknown name is a 400.
pub(crate) fn parse_scopes(names: &[String]) -> Result<ScopeSet, ApiError> {
    names
        .iter()
        .map(|name| {
            Scope::parse(name).ok_or_else(|| ApiError::bad_request(format!("unknown scope {name}")))
        })
        .collect()
}

/// `required_claim` in a request body: `{"claim", "value"}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequiredClaimBody {
    claim: String,
    value: String,
}

impl From<RequiredClaimBody> for RequiredClaim {
    fn from(body: RequiredClaimBody) -> Self {
        Self {
            claim: body.claim,
            value: body.value,
        }
    }
}

/// `clients` in a request body: the device and loopback flows' client ids, each with an
/// optional secret.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NamedClientsBody {
    device: Option<NamedClientBody>,
    loopback: Option<NamedClientBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedClientBody {
    client_id: String,
    client_secret: Option<String>,
}

impl From<NamedClientBody> for NamedClient {
    fn from(body: NamedClientBody) -> Self {
        Self {
            client_id: body.client_id,
            secret: body.client_secret.map(ClientSecret::new),
        }
    }
}

impl From<NamedClientsBody> for NamedClients {
    fn from(body: NamedClientsBody) -> Self {
        Self {
            device: body.device.map(Into::into),
            loopback: body.loopback.map(Into::into),
        }
    }
}

/// Reads a field that may be absent (the outer `None`, through `#[serde(default)]`),
/// `null` or a value.
pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// An absent `required_claim` keeps the stored one, `null` clears it, an object sets it.
pub(crate) fn required_claim_change(
    field: Option<Option<RequiredClaimBody>>,
) -> RequiredClaimChange {
    match field {
        None => RequiredClaimChange::Keep,
        Some(None) => RequiredClaimChange::Clear,
        Some(Some(body)) => RequiredClaimChange::Set(body.into()),
    }
}

/// The issuer's required claim as a response shows it: the claim name, never the value.
pub(crate) fn required_claim_json(issuer: &Issuer) -> Value {
    issuer
        .required_claim
        .as_ref()
        .map_or(Value::Null, |condition| json!({"claim": condition.claim}))
}
