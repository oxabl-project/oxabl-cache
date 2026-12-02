use std::time::Duration;

use reqwest::Client;
use serde::Deserialize;

use super::discovery::read_capped;
use oxabl_cache_format::TenantId;

const TIMEOUT: Duration = Duration::from_secs(15);

/// What `GET /v1/auth/login-config` says about the tenant's sign-in. The server is not a root
/// of trust: only the committed `.oxabl/cache.toml` pins an issuer or a client id, so this is a
/// default for a person's sign-in and a signal that the pin is stale, never an input of a check.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct ServerLogin {
    pub issuer: String,
    pub client_id: String,
}

/// Asks the server, or `None` when it does not answer a well-formed 200.
pub(crate) async fn fetch(http: &Client, server: &str, tenant: &TenantId) -> Option<ServerLogin> {
    let url = format!(
        "{}/v1/auth/login-config?tenant={}",
        server.trim_end_matches('/'),
        tenant.to_text()
    );
    let response = http.get(url).timeout(TIMEOUT).send().await.ok()?;
    if response.status().as_u16() != 200 {
        return None;
    }
    let body = read_capped(response).await.ok()?;
    serde_json::from_slice(&body).ok()
}

impl ServerLogin {
    /// Whether the server names `issuer` as the sign-in issuer.
    pub fn is_for(&self, issuer: &str) -> bool {
        self.issuer.trim_end_matches('/') == issuer.trim_end_matches('/')
    }
}
