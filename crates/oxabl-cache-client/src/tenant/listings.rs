//! Reads of the tenant's users, grants and workload policies.

use reqwest::Method;
use serde::Deserialize;

use super::{TenantAdmin, TenantError, TokenGrant, parse};

/// A person who signed in or was registered, keyed by issuer and subject.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UserInfo {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub label: String,
    pub created_at: i64,
    pub disabled_at: Option<i64>,
}

/// A principal's scopes on one cache, or on the whole tenant when `cache` is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GrantInfo {
    pub principal: String,
    pub cache: Option<String>,
    pub scopes: Vec<String>,
}

/// A workload trust policy: which CI identities of an issuer get which scopes. The server
/// lists the claim names, never their values.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PolicyInfo {
    pub id: String,
    pub name: String,
    pub issuer: String,
    pub claims: Vec<String>,
    pub grants: Vec<TokenGrant>,
    pub created_at: i64,
}

#[derive(Deserialize)]
struct Users {
    users: Vec<UserInfo>,
}

#[derive(Deserialize)]
struct Grants {
    grants: Vec<GrantInfo>,
}

#[derive(Deserialize)]
struct Policies {
    policies: Vec<PolicyInfo>,
}

impl TenantAdmin {
    /// The tenant's users, disabled ones included.
    pub async fn list_users(&self) -> Result<Vec<UserInfo>, TenantError> {
        let answer = self.send(Method::GET, "/v1/tenant/users", None).await?;
        Ok(parse::<Users>(&answer)?.users)
    }

    /// Every grant of every principal of the tenant.
    pub async fn list_grants(&self) -> Result<Vec<GrantInfo>, TenantError> {
        let answer = self.send(Method::GET, "/v1/tenant/grants", None).await?;
        Ok(parse::<Grants>(&answer)?.grants)
    }

    /// The tenant's workload trust policies.
    pub async fn list_policies(&self) -> Result<Vec<PolicyInfo>, TenantError> {
        let answer = self
            .send(Method::GET, "/v1/tenant/oidc/policies", None)
            .await?;
        Ok(parse::<Policies>(&answer)?.policies)
    }
}
