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
use crate::config::{ConfigError, LoginPins, roots};
use crate::login::site::Site;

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
    /// No repository names the server or pins the issuer. The ID token goes to `server`, and
    /// whoever runs it can present the token to any cache server that accepts the issuer and
    /// the client id: the server's address is the only root of trust.
    NoRepository {
        server: String,
        issuer: String,
        issuer_source: IssuerSource,
    },
}

/// Where the issuer of a sign-in without a repository came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssuerSource {
    /// The caller passed it (`--issuer`).
    Argument,
    /// The server's `login-config` named it for the tenant.
    Server,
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
            Self::NoRepository {
                server,
                issuer,
                issuer_source,
            } => {
                write!(
                    f,
                    "no .oxabl/cache.toml names this server: the ID token goes to {server}, and whoever runs {server} can use it at any cache server that trusts the issuer; the issuer is {issuer}"
                )?;
                match issuer_source {
                    IssuerSource::Argument => f.write_str(", from --issuer"),
                    IssuerSource::Server => write!(
                        f,
                        ", the one {server} names for this tenant in its login-config; pass --issuer to sign in elsewhere"
                    ),
                }
            }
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

/// The issuer: the argument, else the `[login]` table; with no repository at all, else the
/// one the server names for the tenant. It must be `https` (or loopback `http`) before
/// anything is sent anywhere. The flag tells whether the server named it.
fn issuer_of(
    site: &Site,
    issuer: Option<&str>,
    server: Option<&ServerLogin>,
) -> Result<(Url, bool), LoginError> {
    let (text, from_server) = match (issuer, &site.login) {
        (Some(issuer), _) => (issuer.to_owned(), false),
        (None, Some(login)) => (
            login.issuer.as_str().trim_end_matches('/').to_owned(),
            false,
        ),
        (None, None) if site.repository => {
            return Err(LoginError::Config(ConfigError::Invalid(
                "no issuer: pass --issuer or add [login] issuer to .oxabl/cache.toml",
            )));
        }
        (None, None) => match server {
            Some(server) => (server.issuer.trim_end_matches('/').to_owned(), true),
            None => {
                return Err(LoginError::Config(ConfigError::Invalid(
                    "no issuer: pass --issuer; the server names none for this tenant",
                )));
            }
        },
    };
    let url = Url::parse(&text).map_err(|_| LoginError::Issuer("not a URL"))?;
    endpoint::check_endpoint(&url)
        .map_err(|_| LoginError::Issuer("the issuer URL must be https"))?;
    Ok((url, from_server))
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

/// The target of a sign-in of `flow` at `site`. The server's `login-config` is asked every
/// time, for the flow's secret and the notices; when it cannot be read, the sign-in goes on
/// without them. A repository's committed file is the root of trust for the issuer: the
/// server names it only when there is no repository.
pub(crate) async fn resolve(
    site: &Site,
    flow: SignInFlow,
    issuer: Option<&str>,
    client_id: Option<&str>,
) -> Result<Target, LoginError> {
    let server = fetch_with_roots(site).await;
    let (issuer, from_server) = issuer_of(site, issuer, server.as_ref())?;
    let mut target = choose(
        flow,
        issuer,
        client_id,
        site.login.as_ref(),
        server.as_ref(),
        &site.tenant,
    );
    if !site.repository {
        target.notices.insert(
            0,
            SignInNotice::NoRepository {
                server: site.server.as_str().trim_end_matches('/').to_owned(),
                issuer: target.issuer.as_str().trim_end_matches('/').to_owned(),
                issuer_source: if from_server {
                    IssuerSource::Server
                } else {
                    IssuerSource::Argument
                },
            },
        );
    }
    Ok(target)
}

async fn fetch_with_roots(site: &Site) -> Option<ServerLogin> {
    let roots = roots::load(site.ca_file.as_deref()).ok()?;
    let http = http_client(1, &roots, &site.program).ok()?;
    fetch_server_login(&http, site.server.as_str(), &site.tenant).await
}
