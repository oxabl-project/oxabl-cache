//! Access policies: which claim value signs a person in, and what they get.

use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::{TenantAdmin, TenantError, TokenGrant, parse};

/// An access policy to create. The server stores the value only as a keyed hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccessPolicy {
    pub name: String,
    pub issuer: String,
    pub claim: String,
    pub value: String,
    /// Caches `c_…` the policy grants `scopes` on; `read` and `write:personal` only.
    pub caches: Vec<String>,
    pub scopes: Vec<String>,
}

/// An access policy as the server lists it: never the value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AccessPolicyInfo {
    pub name: String,
    pub issuer: String,
    pub claim: String,
    pub grants: Vec<TokenGrant>,
    pub created_at: i64,
}

#[derive(Deserialize)]
struct Listing {
    policies: Vec<AccessPolicyInfo>,
}

impl TenantAdmin {
    /// The tenant's access policies.
    pub async fn list_access_policies(&self) -> Result<Vec<AccessPolicyInfo>, TenantError> {
        let answer = self
            .send(Method::GET, "/v1/tenant/access-policies", None)
            .await?;
        Ok(parse::<Listing>(&answer)?.policies)
    }

    /// Creates an access policy; `true` when it is new, `false` when the identical one
    /// existed already.
    pub async fn add_access_policy(&self, policy: &NewAccessPolicy) -> Result<bool, TenantError> {
        let grants: Vec<_> = policy
            .caches
            .iter()
            .map(|cache| json!({"cache": cache, "scopes": policy.scopes}))
            .collect();
        let body = json!({
            "name": policy.name,
            "issuer": policy.issuer,
            "claim": policy.claim,
            "value": policy.value,
            "grants": grants,
        });
        let (status, _) = self
            .send_status(Method::POST, "/v1/tenant/access-policies", Some(&body))
            .await?;
        Ok(status == 201)
    }

    /// Deletes the access policy `name`; sessions it granted run to their end.
    pub async fn remove_access_policy(&self, name: &str) -> Result<(), TenantError> {
        self.send(
            Method::DELETE,
            "/v1/tenant/access-policies",
            Some(&json!({ "name": name })),
        )
        .await
        .map(drop)
    }
}
