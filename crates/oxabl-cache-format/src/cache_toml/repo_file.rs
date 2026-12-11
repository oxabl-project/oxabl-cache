use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde::Deserialize;
use url::Url;

use super::{CACHE_TOML_FORMAT, min_client};
use crate::audience::client_id_valid;
use crate::ids::{CacheId, PublicKey, TenantId};

/// The largest file read, in bytes.
pub const MAX_BYTES: usize = 64 * 1024;

const KEYS: [&str; 7] = [
    "format",
    "server",
    "tenant",
    "cache",
    "owner_keys",
    "min_roster_version",
    "login",
];

const LOGIN_KEYS: [&str; 4] = [
    "issuer",
    "client_id",
    "device_client_id",
    "loopback_client_id",
];

const SECRET_REFUSED: &str = "the client secret comes from the server; remove it from cache.toml";

const OWNER_KEY_PREFIX: &str = "ed25519:";

/// Why a `.oxabl/cache.toml` is refused. The texts are the client's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoFileError {
    /// The file is not valid TOML of the expected shape.
    Parse(String),
    /// The file has a key its format does not define; a key of a table is named `table.key`.
    UnknownKey(String),
    /// The file's `format` is above [`CACHE_TOML_FORMAT`].
    NewerFormat {
        /// The file's format.
        found: u64,
        /// The highest format this release reads.
        reads: u64,
        /// The first client release that reads `found`, when this release knows it.
        client: Option<&'static str>,
    },
    /// A value is out of range or malformed.
    Invalid(&'static str),
}

impl fmt::Display for RepoFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(message) => write!(f, "invalid cache configuration: {message}"),
            Self::UnknownKey(key) => write!(
                f,
                "unknown key `{key}` in the cache configuration; the file may need a newer oxabl-cache-client"
            ),
            Self::NewerFormat {
                found,
                reads,
                client,
            } => {
                write!(
                    f,
                    ".oxabl/cache.toml has format {found}; this client reads format {reads} or lower: "
                )?;
                match client {
                    Some(release) => write!(f, "upgrade to oxabl-cache-client {release} or later"),
                    None => f.write_str("upgrade to a newer oxabl-cache-client"),
                }
            }
            Self::Invalid(what) => write!(f, "invalid cache configuration: {what}"),
        }
    }
}

impl std::error::Error for RepoFileError {}

/// The contents of `.oxabl/cache.toml`: the cache identity and the root of trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFile {
    pub server: Url,
    pub tenant: TenantId,
    pub cache: CacheId,
    pub owner_keys: Vec<PublicKey>,
    pub min_roster_version: u64,
    pub login: Option<LoginPins>,
}

/// Where people of this repository sign in: the `[login]` table. `client_id` serves every
/// flow without a key of its own; `device_client_id` serves `login` and `loopback_client_id`
/// serves `join` and the owner's check of join tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPins {
    pub issuer: Url,
    pub client_id: Option<String>,
    pub device_client_id: Option<String>,
    pub loopback_client_id: Option<String>,
}

impl LoginPins {
    /// The issuer as an owner vault pins it: the URL without a trailing slash.
    pub fn vault_issuer(&self) -> &str {
        self.issuer.as_str().trim_end_matches('/')
    }

    /// The client id join tokens carry: `loopback_client_id`, else `client_id`; `None` means the
    /// tenant's default, `oxabl-cache:<tenant>`.
    pub fn join_client_id(&self) -> Option<&str> {
        self.loopback_client_id
            .as_deref()
            .or(self.client_id.as_deref())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLogin {
    issuer: String,
    client_id: Option<String>,
    device_client_id: Option<String>,
    loopback_client_id: Option<String>,
}

#[derive(Deserialize)]
struct Raw {
    server: String,
    tenant: String,
    cache: String,
    owner_keys: Vec<String>,
    min_roster_version: u64,
    login: Option<RawLogin>,
}

/// The file's format; a format above [`CACHE_TOML_FORMAT`] is refused here, before any other
/// key is looked at, since its keys may mean something this release does not know.
fn check_format(table: &toml::Table) -> Result<u64, RepoFileError> {
    let Some(value) = table.get("format") else {
        return Ok(1);
    };
    let format = value
        .as_integer()
        .and_then(|format| u64::try_from(format).ok())
        .filter(|format| *format >= 1)
        .ok_or(RepoFileError::Invalid("format"))?;
    if format > CACHE_TOML_FORMAT {
        return Err(RepoFileError::NewerFormat {
            found: format,
            reads: CACHE_TOML_FORMAT,
            client: min_client(format),
        });
    }
    Ok(format)
}

fn parse_error(error: toml::de::Error) -> RepoFileError {
    RepoFileError::Parse(error.message().to_owned())
}

impl RepoFile {
    /// Reads the file's text: the format first, then the keys it may hold, then each value.
    pub fn parse(text: &str) -> Result<Self, RepoFileError> {
        if text.len() > MAX_BYTES {
            return Err(RepoFileError::Invalid("cache.toml is too large"));
        }
        let table: toml::Table = text.parse().map_err(parse_error)?;
        check_format(&table)?;
        if let Some(key) = table.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(RepoFileError::UnknownKey(key.clone()));
        }
        if let Some(login) = table.get("login").and_then(toml::Value::as_table) {
            if login.contains_key("client_secret") {
                return Err(RepoFileError::Invalid(SECRET_REFUSED));
            }
            if let Some(key) = login.keys().find(|k| !LOGIN_KEYS.contains(&k.as_str())) {
                return Err(RepoFileError::UnknownKey(format!("login.{key}")));
            }
        }
        let raw: Raw = table.try_into().map_err(parse_error)?;
        let owner_keys = raw
            .owner_keys
            .iter()
            .map(|k| parse_owner_key(k))
            .collect::<Result<Vec<_>, _>>()?;
        if owner_keys.is_empty() {
            return Err(RepoFileError::Invalid("owner_keys is empty"));
        }
        Ok(Self {
            server: Url::parse(&raw.server).map_err(|_| RepoFileError::Invalid("server"))?,
            tenant: TenantId::from_text(&raw.tenant)
                .map_err(|_| RepoFileError::Invalid("tenant"))?,
            cache: CacheId::from_text(&raw.cache).map_err(|_| RepoFileError::Invalid("cache"))?,
            owner_keys,
            min_roster_version: raw.min_roster_version,
            login: raw.login.map(login_pins).transpose()?,
        })
    }
}

fn login_pins(login: RawLogin) -> Result<LoginPins, RepoFileError> {
    for (id, key) in [
        (&login.client_id, "login.client_id"),
        (&login.device_client_id, "login.device_client_id"),
        (&login.loopback_client_id, "login.loopback_client_id"),
    ] {
        if id.as_deref().is_some_and(|id| !client_id_valid(id)) {
            return Err(RepoFileError::Invalid(key));
        }
    }
    Ok(LoginPins {
        issuer: Url::parse(&login.issuer).map_err(|_| RepoFileError::Invalid("login.issuer"))?,
        client_id: login.client_id,
        device_client_id: login.device_client_id,
        loopback_client_id: login.loopback_client_id,
    })
}

/// Parses `ed25519:` and the canonical unpadded standard base64 of a 32-byte public key.
pub fn parse_owner_key(text: &str) -> Result<PublicKey, RepoFileError> {
    let invalid = RepoFileError::Invalid("owner_keys holds `ed25519:` and unpadded base64");
    let encoded = text.strip_prefix(OWNER_KEY_PREFIX).ok_or(invalid.clone())?;
    let bytes = STANDARD_NO_PAD
        .decode(encoded)
        .map_err(|_| invalid.clone())?;
    let key = PublicKey::try_from(bytes).map_err(|_| invalid.clone())?;
    if STANDARD_NO_PAD.encode(key) != encoded {
        return Err(invalid);
    }
    Ok(key)
}

/// The `owner_keys` spelling of a public key: `ed25519:` and unpadded standard base64.
pub fn owner_key_text(key: &PublicKey) -> String {
    format!("{OWNER_KEY_PREFIX}{}", STANDARD_NO_PAD.encode(key))
}
