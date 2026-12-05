//! Which issuer, client id and client secret a sign-in uses, and what the person is told about
//! the server's view of them.

use std::fmt;

use oxabl_cache_crypto::SecretString;
use oxabl_cache_format::TenantId;
use serde::Deserialize;
use url::Url;

use super::endpoint;
use super::server_hint::ServerLogin;
use super::{LoginError, fetch_server_login};
use crate::api::http_client;
use crate::auth::id_token::audience;
use crate::config::{Config, ConfigError, LoginPins, roots};

/// The kind of sign-in a client id serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignInFlow {
    /// The device authorization grant of `login`.
    Device,
    /// The authorization code grant with a loopback redirect of `join`.
    Loopback,
}

impl SignInFlow {
    /// `device` or `loopback`, as the protocol spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Loopback => "loopback",
        }
    }

    /// The `[login]` key of `.oxabl/cache.toml` that pins this flow's own client id.
    pub fn key(self) -> &'static str {
        match self {
            Self::Device => "device_client_id",
            Self::Loopback => "loopback_client_id",
        }
    }
}

impl fmt::Display for SignInFlow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Where a flow's own client id stands on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowState {
    /// An accepted audience.
    Active,
    /// Waits for the first sign-in of the administrator who named it.
    Pending,
    /// Another tenant holds the client id.
    Held,
}

impl FlowState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Pending => "pending",
            Self::Held => "held",
        }
    }
}

/// Something the server says about a sign-in that the person should know. None of it changes
/// which client id is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInNotice {
    /// `.oxabl/cache.toml` pins `pinned` for the flow, and the server names `server`.
    StalePin {
        flow: SignInFlow,
        pinned: String,
        server: String,
    },
    /// The client id waits for its first sign-in, which this one is.
    Pending { flow: SignInFlow, client_id: String },
    /// Another tenant holds the client id, so a sign-in with it opens no session.
    Held { flow: SignInFlow, client_id: String },
}

impl fmt::Display for SignInNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StalePin {
                flow,
                pinned,
                server,
            } => write!(
                f,
                ".oxabl/cache.toml pins client id {pinned} for the {flow} sign-in, but the server names {server}; the pin may be stale: if the change is right, set [login] {} in .oxabl/cache.toml",
                flow.key()
            ),
            Self::Pending { flow, client_id } => write!(
                f,
                "client id {client_id} of the {flow} sign-in is pending: this sign-in completes it when you are the administrator who named it"
            ),
            Self::Held { flow, client_id } => write!(
                f,
                "the server says another tenant holds client id {client_id} of the {flow} sign-in, so it opens no session until the operator releases it"
            ),
        }
    }
}

/// What a sign-in of one flow uses.
pub(crate) struct Target {
    pub issuer: Url,
    pub client_id: String,
    /// Sent only as `client_secret` in the token request.
    pub secret: Option<SecretString>,
    pub notices: Vec<SignInNotice>,
}

/// The issuer: the argument, else the `[login]` table. It must be `https` (or loopback
/// `http`) before anything is sent anywhere.
fn issuer_of(pinned: Option<&LoginPins>, issuer: Option<&str>) -> Result<Url, LoginError> {
    let text = match (issuer, pinned) {
        (Some(issuer), _) => issuer.to_owned(),
        (None, Some(login)) => login.issuer.as_str().trim_end_matches('/').to_owned(),
        (None, None) => {
            return Err(LoginError::Config(ConfigError::Invalid(
                "no issuer: pass --issuer or add [login] issuer to .oxabl/cache.toml",
            )));
        }
    };
    let url = Url::parse(&text).map_err(|_| LoginError::Issuer("not a URL"))?;
    endpoint::check_endpoint(&url)
        .map_err(|_| LoginError::Issuer("the issuer URL must be https"))?;
    Ok(url)
}

/// The client id of `flow`, in this order: `client_id` (the command's `--client-id`); the
/// file's key for the flow; the file's `client_id`; the server's client of the flow when it
/// names the same issuer; `oxabl-cache:<tenant>`. The secret is the server's for the flow, and
/// only when the server names the same issuer and the same client id.
fn choose(
    flow: SignInFlow,
    issuer: Url,
    client_id: Option<&str>,
    pinned: Option<&LoginPins>,
    server: Option<&ServerLogin>,
    tenant: &TenantId,
) -> Target {
    let issuer_text = issuer.as_str().trim_end_matches('/');
    let named = server
        .filter(|server| server.is_for(issuer_text))
        .map(|server| server.flow(flow))
        .filter(|named| oxabl_cache_crypto::vault::client_id_valid(&named.client_id));
    let pinned_id = pinned.and_then(|login| login.flow_client_id(flow));
    let chosen = client_id
        .or(pinned_id)
        .map(str::to_owned)
        .or_else(|| named.as_ref().map(|named| named.client_id.clone()))
        .unwrap_or_else(|| audience(tenant));
    let mut notices = Vec::new();
    let mut secret = None;
    if let Some(named) = named {
        if let Some(pinned) = pinned_id.filter(|pinned| *pinned != named.client_id) {
            notices.push(SignInNotice::StalePin {
                flow,
                pinned: pinned.to_owned(),
                server: named.client_id.clone(),
            });
        }
        if named.client_id == chosen {
            match named.state {
                FlowState::Active => {}
                FlowState::Pending => notices.push(SignInNotice::Pending {
                    flow,
                    client_id: chosen.clone(),
                }),
                FlowState::Held => notices.push(SignInNotice::Held {
                    flow,
                    client_id: chosen.clone(),
                }),
            }
            secret = named.secret;
        }
    }
    Target {
        issuer,
        client_id: chosen,
        secret,
        notices,
    }
}

/// The target of a sign-in of `flow` for the repository of `config`. The server's
/// `login-config` is asked every time, for the flow's secret and the notices; when it cannot
/// be read, the sign-in goes on without them.
pub(crate) async fn resolve(
    config: &Config,
    flow: SignInFlow,
    issuer: Option<&str>,
    client_id: Option<&str>,
) -> Result<Target, LoginError> {
    let pinned = config.pins.login.as_ref();
    let issuer = issuer_of(pinned, issuer)?;
    let server = fetch_with_roots(config).await;
    Ok(choose(
        flow,
        issuer,
        client_id,
        pinned,
        server.as_ref(),
        &config.pins.tenant,
    ))
}

async fn fetch_with_roots(config: &Config) -> Option<ServerLogin> {
    let roots = roots::load(config.ca_file.as_deref()).ok()?;
    let http = http_client(1, &roots, &config.program).ok()?;
    fetch_server_login(&http, config.server.as_str(), &config.pins.tenant).await
}
