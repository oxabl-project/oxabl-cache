use std::time::Duration;

use oxabl_cache_crypto::SecretString;
use reqwest::Client;
use serde::Deserialize;

use super::discovery::read_capped;
use super::target::{FlowState, SignInFlow};
use oxabl_cache_format::TenantId;

const TIMEOUT: Duration = Duration::from_secs(15);

/// What `GET /v1/auth/login-config` says about the tenant's sign-in. The server is not a root
/// of trust: only the committed `.oxabl/cache.toml` pins an issuer or a client id, so this is a
/// default for a person's sign-in and a signal that the pin is stale, never an input of a check.
#[derive(Debug, Clone)]
pub(crate) struct ServerLogin {
    pub issuer: String,
    pub client_id: String,
    /// The client of each flow; `None` from a server older than flow client ids.
    pub clients: Option<ServerClients>,
}

#[derive(Debug, Clone)]
pub(crate) struct ServerClients {
    pub device: ServerFlow,
    pub loopback: ServerFlow,
}

/// The client the server names for one flow.
#[derive(Debug, Clone)]
pub(crate) struct ServerFlow {
    pub client_id: String,
    pub state: FlowState,
    /// The flow client's secret, which an installed app ships; never written or shown.
    pub secret: Option<SecretString>,
}

#[derive(Deserialize)]
struct RawLogin {
    issuer: String,
    client_id: String,
    clients: Option<RawClients>,
}

#[derive(Deserialize)]
struct RawClients {
    device: RawFlow,
    loopback: RawFlow,
}

#[derive(Deserialize)]
struct RawFlow {
    client_id: String,
    state: FlowState,
    client_secret: Option<String>,
}

impl From<RawFlow> for ServerFlow {
    fn from(raw: RawFlow) -> Self {
        Self {
            client_id: raw.client_id,
            state: raw.state,
            secret: raw.client_secret.map(SecretString::from),
        }
    }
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
    let raw: RawLogin = serde_json::from_slice(&body).ok()?;
    Some(ServerLogin {
        issuer: raw.issuer,
        client_id: raw.client_id,
        clients: raw.clients.map(|clients| ServerClients {
            device: clients.device.into(),
            loopback: clients.loopback.into(),
        }),
    })
}

impl ServerLogin {
    /// Whether the server names `issuer` as the sign-in issuer.
    pub fn is_for(&self, issuer: &str) -> bool {
        self.issuer.trim_end_matches('/') == issuer.trim_end_matches('/')
    }

    /// The client of `flow`: its entry in `clients`, else the sign-in's client id, which an
    /// older server uses for every flow.
    pub fn flow(&self, flow: SignInFlow) -> ServerFlow {
        match (&self.clients, flow) {
            (Some(clients), SignInFlow::Device) => clients.device.clone(),
            (Some(clients), SignInFlow::Loopback) => clients.loopback.clone(),
            (None, _) => ServerFlow {
                client_id: self.client_id.clone(),
                state: FlowState::Active,
                secret: None,
            },
        }
    }
}
