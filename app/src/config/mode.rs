use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use laravel::config::{Env, Section};
use laravel::http::client::reqwest::Url;

use crate::cache::TenantId;

/// What this install of the app is, read from the environment at start.
///
/// Not a feature flag: a flag keeps its first value in the database, and these decide which
/// routes exist at all.
#[derive(Debug, Clone, Section)]
pub struct AppMode {
    /// The hosted service: accounts, organizations, billing and provisioning.
    #[env("HOSTED", default = false)]
    pub hosted: bool,

    /// The operator console at `/console`. Off, each of its paths is the 404 fallback.
    #[env("OPERATOR_CONSOLE", default = false)]
    pub operator_console: bool,

    /// Self-hosted: the tenant whose administrators use the operator console, after the member
    /// sign-in there. Required when the console is on in a self-hosted install, else unused.
    #[env(with = operator_tenant_from_env)]
    pub operator_tenant: Option<TenantId>,

    /// The address the app calls. It may be an internal one.
    #[env("CACHE_SERVER_URL")]
    pub cache_server_url: Option<ServerUrl>,

    /// The address people's clients reach, written into `.oxabl/cache.toml`. Defaults to `CACHE_SERVER_URL`.
    #[env("CACHE_SERVER_PUBLIC_URL", "CACHE_SERVER_URL")]
    pub cache_server_public_url: Option<ServerUrl>,

    /// A scoped operator token, for the operator console and the hosted service.
    #[env("OXABL_OPERATOR_TOKEN")]
    pub operator_token: Option<OperatorToken>,
}

/// `OPERATOR_TENANT`, which a self-hosted install with the console on cannot start without: the
/// console has no other way to know whose administrators are its operators.
fn operator_tenant_from_env(env: &Env) -> Option<TenantId> {
    let console = env.get::<bool>("OPERATOR_CONSOLE").unwrap_or(false);
    let hosted = env.get::<bool>("HOSTED").unwrap_or(false);
    if console && !hosted {
        let _: String = env.require("OPERATOR_TENANT");
    }

    env.get("OPERATOR_TENANT")
}

/// The origin of a cache server: `http` or `https`, a host, an optional port, and nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerUrl(String);

impl ServerUrl {
    /// The origin without a trailing slash, such as `https://cache.example.com`.
    pub fn origin(&self) -> &str {
        &self.0
    }
}

impl FromStr for ServerUrl {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let url = Url::parse(text).map_err(|_| "expected an http or https address")?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err("expected an http or https address with a host");
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("expected an address without credentials");
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err("expected an origin, without a path, query or fragment");
        }

        Ok(Self(url.origin().ascii_serialization()))
    }
}

impl fmt::Debug for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An operator token. It is never printed: `Debug` shows `[redacted]`, and reading it never
/// fails, so a configuration error cannot echo it.
#[derive(Clone, PartialEq, Eq)]
pub struct OperatorToken(String);

impl OperatorToken {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl FromStr for OperatorToken {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Self, Infallible> {
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Debug for OperatorToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
