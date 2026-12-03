use super::ids::{CacheId, OwnerKey, TenantId};
use crate::config::mode::ServerUrl;

/// The roster version a cache's first roster has.
const FIRST_ROSTER_VERSION: u64 = 1;

/// Where the people of a repository sign in: the `[login]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
}

/// The `.oxabl/cache.toml` that pins a cache, as `oxabl-cache` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheToml<'a> {
    /// `CACHE_SERVER_PUBLIC_URL`: the address people's clients reach.
    pub server: &'a ServerUrl,
    pub tenant: &'a TenantId,
    pub cache: &'a CacheId,
    pub owner_keys: &'a [OwnerKey],
    pub roster_version: u64,
    /// The sign-in issuer and client id, when the tenant has sign-in set up.
    pub login: Option<Login<'a>>,
}

impl CacheToml<'_> {
    /// The file's text, or `None` for a cache with no owner key, which no client can trust.
    ///
    /// A cache with no roster yet pins version 1, the version its first roster has.
    pub fn render(&self) -> Option<String> {
        if self.owner_keys.is_empty() {
            return None;
        }

        let keys: Vec<String> = self
            .owner_keys
            .iter()
            .map(|key| toml_string(&key.to_cache_toml()))
            .collect();
        let mut text = format!(
            "server = {}\ntenant = {}\ncache = {}\nowner_keys = [{}]\nmin_roster_version = {}\n",
            toml_string(self.server.origin()),
            toml_string(self.tenant.as_str()),
            toml_string(self.cache.as_str()),
            keys.join(", "),
            self.roster_version.max(FIRST_ROSTER_VERSION),
        );
        if let Some(login) = &self.login {
            text.push_str(&format!(
                "\n[login]\nissuer = {}\nclient_id = {}\n",
                toml_string(login.issuer),
                toml_string(login.client_id),
            ));
        }

        Some(text)
    }
}

/// A TOML basic string. Control characters are escaped, so a value never breaks the line.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            control if control.is_control() => quoted.push_str(&format!("\\u{:04X}", u32::from(control))),
            other => quoted.push(other),
        }
    }
    quoted.push('"');

    quoted
}
