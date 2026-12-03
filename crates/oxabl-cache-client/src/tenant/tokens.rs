//! The tenant's API tokens: create, list and revoke.

use oxabl_cache_crypto::SecretString;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::{TenantAdmin, TenantError, parse};

/// What a new token carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewToken {
    /// A label for the token list.
    pub name: String,
    /// Protocol scope names: `read`, `write:personal`, `write:trusted`, `cache:admin`,
    /// `tenant:admin`.
    pub scopes: Vec<String>,
    /// The caches the cache scopes apply to, `c_…`.
    pub caches: Vec<String>,
    /// The lifetime; the server's default and maximum apply when `None` or too long.
    pub expires_in_days: Option<u32>,
}

/// A token the server created. The secret exists only here: the server keeps a hash.
#[derive(Debug, Clone)]
pub struct CreatedToken {
    pub id: String,
    pub token: SecretString,
    pub principal: String,
    /// Unix seconds.
    pub expires_at: i64,
}

/// One scope set on one cache, or on the whole tenant when `cache` is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TokenGrant {
    pub cache: Option<String>,
    pub scopes: Vec<String>,
}

/// A token of the tenant, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TokenInfo {
    pub id: String,
    pub name: String,
    pub principal: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub grants: Vec<TokenGrant>,
}

#[derive(Deserialize)]
struct Created {
    id: String,
    token: String,
    principal: String,
    expires_at: i64,
}

#[derive(Deserialize)]
struct Listing {
    tokens: Vec<TokenInfo>,
}

impl TenantAdmin {
    /// Creates a token. The server needs a name, at least one scope and, for cache scopes, at
    /// least one existing cache.
    pub async fn create_token(&self, spec: &NewToken) -> Result<CreatedToken, TenantError> {
        let mut body = json!({
            "name": spec.name,
            "scopes": spec.scopes,
            "caches": spec.caches,
        });
        if let Some(days) = spec.expires_in_days {
            body["expires_in_days"] = days.into();
        }
        let answer = self
            .send(Method::POST, "/v1/tenant/tokens", Some(&body))
            .await?;
        let created: Created = parse(&answer)?;
        Ok(CreatedToken {
            id: created.id,
            token: SecretString::from(created.token),
            principal: created.principal,
            expires_at: created.expires_at,
        })
    }

    /// Every token of the tenant, revoked ones included.
    pub async fn list_tokens(&self) -> Result<Vec<TokenInfo>, TenantError> {
        let answer = self.send(Method::GET, "/v1/tenant/tokens", None).await?;
        Ok(parse::<Listing>(&answer)?.tokens)
    }

    /// Revokes the token `id` at once.
    pub async fn revoke_token(&self, id: &str) -> Result<(), TenantError> {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(TenantError::Invalid(
                "a token id is letters, digits, _ and -",
            ));
        }
        self.send(Method::DELETE, &format!("/v1/tenant/tokens/{id}"), None)
            .await
            .map(drop)
    }
}
