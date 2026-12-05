//! The issuer and client ids the tenant's people sign in with.

use oxabl_cache_crypto::{ExposeSecret, SecretString};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::issuers::{RequiredClaim, claim_name};
use super::{TenantAdmin, TenantError, parse};
use crate::login::{FlowState, SignInFlow};

/// The tenant's sign-in pair.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SignIn {
    pub issuer: String,
    pub client_id: String,
    /// The name of the claim the issuer requires of every token, never its value.
    #[serde(default, deserialize_with = "claim_name")]
    pub required_claim: Option<String>,
    /// The client of the device and loopback flows; `None` from a server older than flow
    /// client ids.
    #[serde(default)]
    pub clients: Option<SignInClients>,
}

/// The client each flow uses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SignInClients {
    pub device: FlowClientInfo,
    pub loopback: FlowClientInfo,
}

/// A flow's client as the tenant's administrator sees it: never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FlowClientInfo {
    pub client_id: String,
    pub state: FlowState,
    /// Until when a pending client id waits for its first sign-in, unix seconds.
    #[serde(default)]
    pub pending_until: Option<i64>,
    #[serde(default)]
    pub secret_set: bool,
}

impl SignInClients {
    pub fn flow(&self, flow: SignInFlow) -> &FlowClientInfo {
        match flow {
            SignInFlow::Device => &self.device,
            SignInFlow::Loopback => &self.loopback,
        }
    }
}

/// What a flow client change does to the flow's secret.
pub enum SecretChange {
    /// The stored secret stays while the client id stays; a new client id has none.
    Keep,
    /// The secret becomes this one.
    Set(SecretString),
    /// The secret is removed.
    Clear,
}

/// Where a flow's client id stands after a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowClientSet {
    /// Proven: an accepted audience of the sign-in issuer.
    Active,
    /// Waits until this unix time for the first sign-in of the administrator who named it.
    Pending { until: i64 },
}

#[derive(Deserialize)]
struct PendingAnswer {
    pending_until: i64,
}

/// What a sign-in change does to the issuer's required claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimChange {
    /// The stored claim stays, and the proof must carry it.
    Keep,
    /// The claim becomes this one, and the proof must carry its value.
    Set(RequiredClaim),
    /// The claim is removed; the server refuses it on a shared issuer.
    Clear,
}

impl TenantAdmin {
    /// The tenant's sign-in pair, or `None` when it has none.
    pub async fn sign_in(&self) -> Result<Option<SignIn>, TenantError> {
        match self.send(Method::GET, "/v1/tenant/sign-in", None).await {
            Ok(answer) => Ok(Some(parse(&answer)?)),
            Err(TenantError::Refused { status: 404, .. }) => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// Makes (`issuer`, `client_id`) the tenant's sign-in. `id_token` is a fresh ID token of
    /// the issuer for that client id: it proves the tenant owns the registration. The server
    /// refuses a token that is too old, used before, or without the required claim.
    pub async fn set_sign_in(
        &self,
        issuer: &str,
        client_id: &str,
        id_token: &SecretString,
        claim: &ClaimChange,
    ) -> Result<(), TenantError> {
        let mut body = json!({
            "issuer": issuer,
            "client_id": client_id,
            "id_token": id_token.expose_secret(),
        });
        match claim {
            ClaimChange::Keep => {}
            ClaimChange::Clear => body["required_claim"] = Value::Null,
            ClaimChange::Set(required) => {
                body["required_claim"] = json!({"claim": required.claim, "value": required.value});
            }
        }
        self.send(Method::PUT, "/v1/tenant/sign-in", Some(&body))
            .await
            .map(drop)
    }

    /// Makes `client_id` the own client id of `flow`. With `id_token`, a fresh ID token of the
    /// sign-in issuer for exactly `client_id`, it is proven at once; without, it waits, pending,
    /// for the first sign-in of the person who names it. The secret is sent only in this
    /// request's body.
    pub async fn set_flow_client(
        &self,
        flow: SignInFlow,
        client_id: &str,
        id_token: Option<&SecretString>,
        secret: &SecretChange,
    ) -> Result<FlowClientSet, TenantError> {
        let mut body = json!({"client_id": client_id});
        if let Some(id_token) = id_token {
            body["id_token"] = json!(id_token.expose_secret());
        }
        match secret {
            SecretChange::Keep => {}
            SecretChange::Clear => body["client_secret"] = Value::Null,
            SecretChange::Set(secret) => body["client_secret"] = json!(secret.expose_secret()),
        }
        let (status, answer) = self
            .send_status(
                Method::PUT,
                &format!("/v1/tenant/sign-in/clients/{}", flow.name()),
                Some(&body),
            )
            .await?;
        if status == 202 {
            let pending: PendingAnswer = parse(&answer)?;
            return Ok(FlowClientSet::Pending {
                until: pending.pending_until,
            });
        }
        Ok(FlowClientSet::Active)
    }

    /// Removes the own client id of `flow`: the flow uses the sign-in's client id again, and
    /// the old one stays reserved for this tenant for 14 days.
    pub async fn clear_flow_client(&self, flow: SignInFlow) -> Result<(), TenantError> {
        self.send(
            Method::DELETE,
            &format!("/v1/tenant/sign-in/clients/{}", flow.name()),
            None,
        )
        .await
        .map(drop)
    }

    /// Clears the sign-in and releases its client id.
    pub async fn clear_sign_in(&self) -> Result<(), TenantError> {
        self.send(Method::DELETE, "/v1/tenant/sign-in", None)
            .await
            .map(drop)
    }
}
