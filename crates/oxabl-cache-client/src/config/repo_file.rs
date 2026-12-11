use std::fs;
use std::io::Read;
use std::path::Path;

use oxabl_cache_format::{CacheId, PublicKey, TenantId};
use serde::Deserialize;
use url::Url;

use super::error::ConfigError;
use super::format::check_format;
use super::owner_key::parse_owner_key;
use crate::login::SignInFlow;

const KEYS: [&str; 7] = [
    "format",
    "server",
    "tenant",
    "cache",
    "owner_keys",
    "min_roster_version",
    "login",
];
const MAX_BYTES: u64 = 64 * 1024;

/// The contents of `.oxabl/cache.toml`: the cache identity and the root of trust.
pub(crate) struct RepoFile {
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
pub(crate) struct LoginPins {
    pub issuer: Url,
    pub client_id: Option<String>,
    pub device_client_id: Option<String>,
    pub loopback_client_id: Option<String>,
}

impl LoginPins {
    /// The id the file pins for `flow`: its own key, else `client_id`.
    pub fn flow_client_id(&self, flow: SignInFlow) -> Option<&str> {
        let own = match flow {
            SignInFlow::Device => self.device_client_id.as_deref(),
            SignInFlow::Loopback => self.loopback_client_id.as_deref(),
        };
        own.or(self.client_id.as_deref())
    }

    /// Every client id the file pins, each once.
    pub fn client_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for id in [
            &self.client_id,
            &self.device_client_id,
            &self.loopback_client_id,
        ]
        .into_iter()
        .flatten()
        {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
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

const LOGIN_KEYS: [&str; 4] = [
    "issuer",
    "client_id",
    "device_client_id",
    "loopback_client_id",
];

const SECRET_REFUSED: &str = "the client secret comes from the server; remove it from cache.toml";

#[derive(Deserialize)]
struct Raw {
    server: String,
    tenant: String,
    cache: String,
    owner_keys: Vec<String>,
    min_roster_version: u64,
    login: Option<RawLogin>,
}

fn io(error: std::io::Error) -> ConfigError {
    ConfigError::Io(error.kind())
}

fn locate(root: &Path) -> Result<fs::File, ConfigError> {
    let root = fs::canonicalize(root).map_err(io)?;
    let path = root.join(".oxabl").join("cache.toml");
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ConfigError::MissingFile(path));
        }
        Err(e) => return Err(io(e)),
    };
    if !meta.is_file() {
        return Err(ConfigError::NotRegularFile(path));
    }
    let resolved = fs::canonicalize(&path).map_err(io)?;
    if !resolved.starts_with(&root) {
        return Err(ConfigError::NotRegularFile(path));
    }
    let file = fs::File::open(&path).map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(ConfigError::NotRegularFile(path));
    }
    Ok(file)
}

impl RepoFile {
    pub fn read(root: &Path) -> Result<Self, ConfigError> {
        let mut text = String::new();
        locate(root)?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(io)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(ConfigError::Invalid("cache.toml is too large"));
        }
        Self::parse(&text)
    }

    pub(crate) fn parse(text: &str) -> Result<Self, ConfigError> {
        let table: toml::Table = text
            .parse()
            .map_err(|e: toml::de::Error| ConfigError::Parse(e.message().to_owned()))?;
        check_format(&table)?;
        if let Some(key) = table.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(ConfigError::UnknownKey(key.clone()));
        }
        if let Some(login) = table.get("login").and_then(toml::Value::as_table) {
            if login.contains_key("client_secret") {
                return Err(ConfigError::Invalid(SECRET_REFUSED));
            }
            if let Some(key) = login.keys().find(|k| !LOGIN_KEYS.contains(&k.as_str())) {
                return Err(ConfigError::UnknownKey(format!("login.{key}")));
            }
        }
        let raw: Raw = table
            .try_into()
            .map_err(|e: toml::de::Error| ConfigError::Parse(e.message().to_owned()))?;
        let owner_keys = raw
            .owner_keys
            .iter()
            .map(|k| parse_owner_key(k))
            .collect::<Result<Vec<_>, _>>()?;
        if owner_keys.is_empty() {
            return Err(ConfigError::Invalid("owner_keys is empty"));
        }
        Ok(Self {
            server: Url::parse(&raw.server).map_err(|_| ConfigError::Invalid("server"))?,
            tenant: TenantId::from_text(&raw.tenant).map_err(|_| ConfigError::Invalid("tenant"))?,
            cache: CacheId::from_text(&raw.cache).map_err(|_| ConfigError::Invalid("cache"))?,
            owner_keys,
            min_roster_version: raw.min_roster_version,
            login: raw
                .login
                .map(|login| {
                    for (id, key) in [
                        (&login.client_id, "login.client_id"),
                        (&login.device_client_id, "login.device_client_id"),
                        (&login.loopback_client_id, "login.loopback_client_id"),
                    ] {
                        if id
                            .as_deref()
                            .is_some_and(|id| !oxabl_cache_crypto::vault::client_id_valid(id))
                        {
                            return Err(ConfigError::Invalid(key));
                        }
                    }
                    Ok::<_, ConfigError>(LoginPins {
                        issuer: Url::parse(&login.issuer)
                            .map_err(|_| ConfigError::Invalid("login.issuer"))?,
                        client_id: login.client_id,
                        device_client_id: login.device_client_id,
                        loopback_client_id: login.loopback_client_id,
                    })
                })
                .transpose()?,
        })
    }
}
