//! The tenant administrator's API: tokens, issuers, sign-in, access policies, the caches' own
//! hard quotas and reads of the tenant's users, grants and policies.

mod access_policies;
mod cache_toml;
mod caches;
mod issuers;
mod listings;
mod sign_in;
mod tokens;
mod webhooks;

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use oxabl_cache_crypto::{ExposeSecret, SecretString};
use oxabl_cache_format::TenantId;
use reqwest::{Client, Method};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::api::http_client;
use crate::auth::Authenticator;
use crate::config::{Config, ConfigError, Credentials, Program, check_server, roots};
use crate::error::OpenError;
use crate::me::Me;
use crate::state::StateDirs;

pub use access_policies::{AccessPolicyInfo, NewAccessPolicy};
pub use caches::TenantCacheInfo;
pub use issuers::{IssuerInfo, NewIssuer, RequiredClaim};
pub use listings::{GrantInfo, PolicyInfo, UserInfo};
pub use sign_in::{
    ClaimChange, FlowClientInfo, FlowClientSet, SecretChange, SignIn, SignInClients,
};
pub use tokens::{CreatedToken, NewToken, TokenGrant, TokenInfo};
pub use webhooks::{CreatedWebhook, WebhookAdmin, WebhookInfo};

const BODY_CAP: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// Why a tenant call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TenantError {
    Open(OpenError),
    /// The server does not know the token: it is wrong, expired, revoked or of another server.
    Authentication,
    /// The token is valid but not a `tenant:admin` token.
    NotTenantAdmin,
    /// The token belongs to another tenant than the repository's.
    WrongTenant,
    /// The input is malformed.
    Invalid(&'static str),
    /// The issuer is a shared one, which the server registers or keeps only with a required
    /// claim (400 with the reason `required_claim_needed`). Holds the server's own sentence.
    RequiredClaimNeeded(String),
    /// The server answered an error.
    Refused {
        status: u16,
        code: Option<String>,
        message: Option<String>,
    },
    Unreachable,
    /// The server's answer is not what the protocol defines.
    Malformed,
}

impl fmt::Display for TenantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(e) => e.fmt(f),
            Self::Authentication => {
                f.write_str("the server does not accept the token: it is wrong, expired or revoked")
            }
            Self::NotTenantAdmin => f.write_str("the token does not carry tenant:admin"),
            Self::WrongTenant => {
                f.write_str("the token belongs to another tenant than the cache's")
            }
            Self::Invalid(what) => write!(f, "invalid input: {what}"),
            Self::RequiredClaimNeeded(message) => f.write_str(message),
            Self::Refused {
                status,
                code,
                message,
            } => {
                write!(f, "the server refused the request: {status}")?;
                if let Some(code) = code {
                    write!(f, " {code}")?;
                }
                if let Some(message) = message {
                    write!(f, " ({message})")?;
                }
                Ok(())
            }
            Self::Unreachable => f.write_str("the cache server is unreachable"),
            Self::Malformed => f.write_str("the cache server sent a malformed answer"),
        }
    }
}

impl std::error::Error for TenantError {}

impl From<ConfigError> for TenantError {
    fn from(e: ConfigError) -> Self {
        Self::Open(e.into())
    }
}

impl From<OpenError> for TenantError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

/// Which tenant on which server a tenant call is about, and how it authenticates. It needs no
/// `.oxabl/cache.toml`: a tenant's administrator can work before any repository pins a cache.
#[derive(Clone)]
pub struct TenantTarget {
    server: Url,
    tenant: TenantId,
    client_ids: Vec<String>,
    credentials: Credentials,
    state_dir: Option<PathBuf>,
    ca_file: Option<PathBuf>,
    program: Program,
}

impl TenantTarget {
    /// The tenant `tenant`, `t_…`, on `server`, with the credential sources of
    /// [`Credentials::Auto`].
    pub fn new(server: Url, tenant: &str) -> Result<Self, TenantError> {
        let tenant = TenantId::from_text(tenant)
            .map_err(|_| TenantError::Invalid("a tenant id is t_ and 26 base32 characters"))?;
        Ok(Self {
            server,
            tenant,
            client_ids: Vec::new(),
            credentials: Credentials::Auto,
            state_dir: None,
            ca_file: None,
            program: Program::default(),
        })
    }

    /// The tenant, server, `[login]` client ids, credentials, state directory and CA file of
    /// `config`.
    pub fn from_config(config: &Config) -> Self {
        Self {
            server: config.server.clone(),
            tenant: config.pins.tenant,
            client_ids: config.pins.client_ids(),
            credentials: config.credentials.clone(),
            state_dir: config.state_dir.clone(),
            ca_file: config.ca_file.clone(),
            program: config.program.clone(),
        }
    }

    pub fn with_credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = credentials;
        self
    }

    /// A client id an ID-token credential may carry as its audience, besides
    /// `oxabl-cache:<tenant>`; each call adds one.
    pub fn with_client_id(mut self, client_id: &str) -> Self {
        if !self.client_ids.iter().any(|id| id == client_id) {
            self.client_ids.push(client_id.to_owned());
        }
        self
    }

    pub fn with_state_dir(mut self, dir: PathBuf) -> Self {
        self.state_dir = Some(dir);
        self
    }

    pub fn with_ca_file(mut self, path: PathBuf) -> Self {
        self.ca_file = Some(path);
        self
    }

    /// The name of the calling program in the `User-Agent`, as [`Config::with_program`].
    pub fn with_program(mut self, program: &str) -> Self {
        self.program = Program::new(program);
        self
    }

    pub fn server(&self) -> &Url {
        &self.server
    }

    /// The tenant id, `t_…`.
    pub fn tenant(&self) -> String {
        self.tenant.to_text()
    }

    pub(crate) fn tenant_id(&self) -> TenantId {
        self.tenant
    }

    pub(crate) fn state_dir(&self) -> Option<&std::path::Path> {
        self.state_dir.as_deref()
    }

    pub(crate) fn program(&self) -> &Program {
        &self.program
    }

    pub(crate) fn ca_file(&self) -> Option<&std::path::Path> {
        self.ca_file.as_deref()
    }
}

#[derive(Deserialize)]
struct Envelope {
    error: EnvelopeError,
}

#[derive(Deserialize)]
struct EnvelopeError {
    code: Option<String>,
    message: Option<String>,
    reason: Option<String>,
}

/// The stable reason of a 400 for a shared issuer left without a required claim.
const REQUIRED_CLAIM_NEEDED: &str = "required_claim_needed";

/// An authenticated connection to a server: the HTTP client, the server and the bearer token.
struct Wire {
    http: Client,
    server: String,
    token: SecretString,
}

/// The tenant API as a `tenant:admin` credential uses it.
pub struct TenantAdmin {
    wire: Wire,
    me: Me,
}

impl TenantAdmin {
    /// Checks with the server that `token` is a `tenant:admin` token of the tenant that
    /// `config` pins. Nothing else of `config` is used.
    pub async fn open(config: &Config, token: SecretString) -> Result<Self, TenantError> {
        Self::open_as(
            &TenantTarget::from_config(config).with_credentials(Credentials::Token(token)),
        )
        .await
    }

    /// Resolves the credential of `target` (a token, a CI identity or the stored login
    /// session) and checks with the server that it is a `tenant:admin` credential of the
    /// target's tenant.
    pub async fn open_as(target: &TenantTarget) -> Result<Self, TenantError> {
        let mut admin = Self {
            wire: Wire::establish(target).await?,
            me: Me {
                tenant: String::new(),
                tenant_admin: false,
                caches: Vec::new(),
            },
        };
        let body = admin.send(Method::GET, "/v1/me", None).await?;
        admin.me = serde_json::from_slice(&body).map_err(|_| TenantError::Malformed)?;
        if admin.me.tenant != target.tenant.to_text() {
            return Err(TenantError::WrongTenant);
        }
        if !admin.me.tenant_admin {
            return Err(TenantError::NotTenantAdmin);
        }
        Ok(admin)
    }

    /// The tenant id, `t_…`.
    pub fn tenant(&self) -> &str {
        &self.me.tenant
    }

    /// Whether the tenant has the cache `cache`, `c_…`.
    pub fn has_cache(&self, cache: &str) -> bool {
        self.me.caches.iter().any(|c| c.id == cache)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Vec<u8>, TenantError> {
        self.wire.send(method, path, body).await
    }

    /// Like `send`, with the success status: a creation is 201, the identical one again 200.
    async fn send_status(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Vec<u8>), TenantError> {
        self.wire.send_status(method, path, body).await
    }
}

impl Wire {
    /// Resolves the credential of `target` (a token, a CI identity or the stored login
    /// session). Whether it carries any scope is for the server to say.
    async fn establish(target: &TenantTarget) -> Result<Self, TenantError> {
        check_server(&target.server)?;
        let roots = roots::load(target.ca_file.as_deref())?;
        let http = http_client(1, &roots, &target.program).map_err(|_| TenantError::Unreachable)?;
        let server = target.server.as_str().trim_end_matches('/').to_owned();
        let state = StateDirs::new(target.state_dir.as_deref());
        let auth = Authenticator::establish(
            &target.credentials,
            &http,
            &target.server,
            target.tenant,
            &target.client_ids,
            &state,
        )
        .await?;
        let (_, token) = auth.bearer();
        Ok(Self {
            http,
            server,
            token,
        })
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Vec<u8>, TenantError> {
        self.send_status(method, path, body)
            .await
            .map(|(_, bytes)| bytes)
    }

    /// Like `send`, with the success status: a creation is 201, the identical one again 200.
    async fn send_status(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Vec<u8>), TenantError> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.server))
            .bearer_auth(self.token.expose_secret())
            .timeout(TIMEOUT);
        if let Some(body) = body {
            request = request.json(body);
        }
        let mut response = request.send().await.map_err(|_| TenantError::Unreachable)?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| TenantError::Unreachable)?
        {
            if bytes.len() + chunk.len() > BODY_CAP {
                return Err(TenantError::Malformed);
            }
            bytes.extend_from_slice(&chunk);
        }
        match status {
            200..=299 => Ok((status, bytes)),
            401 => Err(TenantError::Authentication),
            _ => {
                let envelope = serde_json::from_slice::<Envelope>(&bytes).ok();
                if let Some(error) = envelope.as_ref().map(|e| &e.error)
                    && status == 400
                    && error.reason.as_deref() == Some(REQUIRED_CLAIM_NEEDED)
                {
                    return Err(TenantError::RequiredClaimNeeded(
                        error.message.clone().unwrap_or_default(),
                    ));
                }
                Err(TenantError::Refused {
                    status,
                    code: envelope.as_ref().and_then(|e| e.error.code.clone()),
                    message: envelope.and_then(|e| e.error.message),
                })
            }
        }
    }
}

/// Parses a JSON answer, or [`TenantError::Malformed`].
fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, TenantError> {
    serde_json::from_slice(bytes).map_err(|_| TenantError::Malformed)
}
