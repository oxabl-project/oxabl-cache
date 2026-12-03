//! The tenant's registered issuers: list, add and remove.

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{TenantAdmin, TenantError, parse};

/// The organization an issuer is restricted to: every token of the issuer must carry `value`
/// in the claim `claim`, as a scalar or as a member of an array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredClaim {
    pub claim: String,
    pub value: String,
}

/// An issuer to register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIssuer {
    pub url: String,
    /// `github`, `gitlab` or `custom`; the server's default is `custom`.
    pub shape: Option<String>,
    /// The immutable id claims of a `custom` issuer.
    pub id_claims: Vec<String>,
    /// Needed for a shared issuer such as Google, GitLab.com or GitHub Actions.
    pub required_claim: Option<RequiredClaim>,
}

/// A registered issuer. The server never shows the required claim's value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IssuerInfo {
    pub issuer: String,
    pub shape: String,
    /// The alternatives of immutable id claims.
    pub id_claims: Vec<Vec<String>>,
    pub audiences: Vec<String>,
    #[serde(deserialize_with = "claim_name")]
    pub required_claim: Option<String>,
    pub created_at: i64,
    /// The origins of the issuer's token endpoint and key set; `None` when unknown. Only the
    /// list carries them.
    #[serde(default)]
    pub token_endpoint_origin: Option<String>,
    #[serde(default)]
    pub jwks_uri_origin: Option<String>,
}

fn claim_name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Named {
        claim: String,
    }
    Ok(Option::<Named>::deserialize(d)?.map(|named| named.claim))
}

#[derive(Deserialize)]
struct Listing {
    issuers: Vec<IssuerInfo>,
}

/// What the server says about a refused registration of a shared issuer.
fn needs_claim(error: TenantError, sent_claim: bool) -> TenantError {
    match error {
        TenantError::Refused {
            status: 400,
            message: Some(message),
            ..
        } if !sent_claim && message.contains("required_claim") => {
            TenantError::RequiredClaimNeeded(message)
        }
        other => other,
    }
}

impl TenantAdmin {
    /// The tenant's issuers.
    pub async fn list_issuers(&self) -> Result<Vec<IssuerInfo>, TenantError> {
        let answer = self
            .send(Method::GET, "/v1/tenant/oidc/issuers", None)
            .await?;
        Ok(parse::<Listing>(&answer)?.issuers)
    }

    /// Registers an issuer after the server vetted it. The flag is `true` when it is new and
    /// `false` when the identical registration existed already.
    pub async fn add_issuer(&self, issuer: &NewIssuer) -> Result<(IssuerInfo, bool), TenantError> {
        let mut body = json!({"issuer": issuer.url, "id_claims": issuer.id_claims});
        if let Some(shape) = &issuer.shape {
            body["shape"] = Value::from(shape.as_str());
        }
        if let Some(required) = &issuer.required_claim {
            body["required_claim"] = json!({"claim": required.claim, "value": required.value});
        }
        let (status, answer) = self
            .send_status(Method::POST, "/v1/tenant/oidc/issuers", Some(&body))
            .await
            .map_err(|error| needs_claim(error, issuer.required_claim.is_some()))?;
        Ok((parse(&answer)?, status == 201))
    }

    /// Removes an issuer. The server revokes the sessions opened through its policies and
    /// users and deletes the sign-in and access policies that use it.
    pub async fn remove_issuer(&self, issuer: &str) -> Result<(), TenantError> {
        self.send(
            Method::DELETE,
            "/v1/tenant/oidc/issuers",
            Some(&json!({ "issuer": issuer })),
        )
        .await
        .map(drop)
    }
}
