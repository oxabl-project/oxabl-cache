use std::fmt;
use std::io;
use std::path::PathBuf;

use oxabl_cache_format::cache_toml::RepoFileError;

/// Why a configuration is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigError {
    /// `.oxabl/cache.toml` does not exist.
    MissingFile(PathBuf),
    /// `.oxabl/cache.toml` is not a regular file inside the repository root.
    NotRegularFile(PathBuf),
    /// The file could not be read.
    Io(io::ErrorKind),
    /// The file is not valid TOML of the expected shape.
    Parse(String),
    /// The file has a key its format does not define; a key of a table is named `table.key`.
    UnknownKey(String),
    /// The file's `format` is above the highest this client reads.
    NewerFormat {
        /// The file's format.
        found: u64,
        /// The highest format this client reads.
        reads: u64,
        /// The first client release that reads `found`, when this client knows it.
        client: Option<&'static str>,
    },
    /// A value is out of range or malformed.
    Invalid(&'static str),
    /// The environment tries to override a trust field, named here.
    TrustOverride(&'static str),
    /// An environment variable holds an unusable value.
    Environment(&'static str),
    /// The server URL is not `https`, or `http` on a loopback address.
    InsecureServer,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFile(path) => write!(f, "{} does not exist", path.display()),
            Self::NotRegularFile(path) => write!(
                f,
                "{} is not a regular file inside the repository",
                path.display()
            ),
            Self::Io(kind) => write!(f, "cannot read the cache configuration: {kind}"),
            Self::Parse(message) => RepoFileError::Parse(message.clone()).fmt(f),
            Self::UnknownKey(key) => RepoFileError::UnknownKey(key.clone()).fmt(f),
            Self::NewerFormat {
                found,
                reads,
                client,
            } => RepoFileError::NewerFormat {
                found: *found,
                reads: *reads,
                client: *client,
            }
            .fmt(f),
            Self::Invalid(what) => RepoFileError::Invalid(what).fmt(f),
            Self::TrustOverride(variable) => write!(
                f,
                "{variable} cannot override a trust field of .oxabl/cache.toml"
            ),
            Self::Environment(variable) => write!(f, "{variable} holds an unusable value"),
            Self::InsecureServer => {
                f.write_str("the server URL must be https, or http on a loopback address")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<RepoFileError> for ConfigError {
    fn from(error: RepoFileError) -> Self {
        match error {
            RepoFileError::Parse(message) => Self::Parse(message),
            RepoFileError::UnknownKey(key) => Self::UnknownKey(key),
            RepoFileError::NewerFormat {
                found,
                reads,
                client,
            } => Self::NewerFormat {
                found,
                reads,
                client,
            },
            RepoFileError::Invalid(what) => Self::Invalid(what),
        }
    }
}
