//! The issuer and client id the tenant's people sign in with.

use oxabl_cache_crypto::{ExposeSecret, SecretString};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::issuers::{RequiredClaim, claim_name};
use super::{TenantAdmin, TenantError, parse};

/// The tenant's sign-in pair.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SignIn {
    pub issuer: String,
    pub client_id: String,
    /// The name of the claim the issuer requires of every token, never its value.
    #[serde(default, deserialize_with = "claim_name")]
    pub required_claim: Option<String>,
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

    /// Clears the sign-in and releases its client id.
    pub async fn clear_sign_in(&self) -> Result<(), TenantError> {
        self.send(Method::DELETE, "/v1/tenant/sign-in", None)
            .await
            .map(drop)
    }
}
