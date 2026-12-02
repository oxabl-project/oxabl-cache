use std::fmt;
use std::io;

use crate::config::ConfigError;
use crate::error::{IdTokenError, OpenError};

/// Why a login or logout did not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoginError {
    Config(ConfigError),
    /// The issuer's discovery document is missing, unreachable or inconsistent.
    Issuer(&'static str),
    /// The identity provider or the cache server could not be reached. Carries the transport
    /// error's text, which names the URL but never a header or a body.
    Unreachable(String),
    /// The user denied the request.
    Denied,
    /// The code expired before it was approved.
    Expired,
    /// The identity provider refused the request or answered something the grant does not allow.
    Protocol(&'static str),
    /// The ID token cannot be sent to the cache server.
    IdToken(IdTokenError),
    /// The cache server did not open a session for the ID token.
    Exchange(OpenError),
    State(io::ErrorKind),
    /// The cache server did not file the join request.
    JoinRefused {
        status: u16,
    },
}

impl fmt::Display for LoginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(e) => e.fmt(f),
            Self::Issuer(what) => write!(f, "issuer: {what}"),
            Self::Unreachable(cause) => write!(f, "the identity provider is unreachable: {cause}"),
            Self::Denied => f.write_str("the login was denied"),
            Self::Expired => f.write_str("the login code expired before it was approved"),
            Self::Protocol(what) => write!(f, "identity provider: {what}"),
            Self::IdToken(e) => e.fmt(f),
            Self::Exchange(e) => write!(f, "the cache server did not open a session: {e}"),
            Self::State(kind) => write!(f, "local state: {kind}"),
            Self::JoinRefused { status } => {
                write!(
                    f,
                    "the cache server did not file the join request ({status})"
                )
            }
        }
    }
}

impl std::error::Error for LoginError {}

impl LoginError {
    /// [`Self::Unreachable`] with `error` and each of its sources.
    pub(crate) fn unreachable(error: &(dyn std::error::Error + 'static)) -> Self {
        let mut cause = error.to_string();
        let mut source = error.source();
        while let Some(inner) = source {
            cause.push_str(": ");
            cause.push_str(&inner.to_string());
            source = inner.source();
        }
        Self::Unreachable(cause)
    }
}

impl From<ConfigError> for LoginError {
    fn from(e: ConfigError) -> Self {
        Self::Config(e)
    }
}
