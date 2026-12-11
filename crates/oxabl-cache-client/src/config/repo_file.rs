use std::fs;
use std::io::Read;
use std::path::Path;

use oxabl_cache_format::cache_toml::{self, MAX_BYTES, RepoFile};
use url::Url;

use super::error::ConfigError;
use crate::login::SignInFlow;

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

/// Reads `<root>/.oxabl/cache.toml` with the parser every reader of the file shares.
pub(crate) fn read(root: &Path) -> Result<RepoFile, ConfigError> {
    let mut text = String::new();
    locate(root)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(io)?;
    Ok(RepoFile::parse(&text)?)
}

impl From<cache_toml::LoginPins> for LoginPins {
    fn from(login: cache_toml::LoginPins) -> Self {
        Self {
            issuer: login.issuer,
            client_id: login.client_id,
            device_client_id: login.device_client_id,
            loopback_client_id: login.loopback_client_id,
        }
    }
}
