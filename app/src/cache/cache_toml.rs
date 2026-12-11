use super::ids::{CacheId, OwnerKey, TenantId};
use super::protocol::{FlowState, LoginClient, LoginConfig};
use crate::config::mode::ServerUrl;

/// The roster version a cache's first roster has.
const FIRST_ROSTER_VERSION: u64 = 1;

/// Each format of `.oxabl/cache.toml` and the first `oxabl-cache-client` release that reads every
/// key of it, as the client knows them (`crates/oxabl-cache-client/src/config/format.rs`). Format 1
/// is the file without `format`; its `[login]` table came with 0.4.0.
const INTRODUCED_IN: [(u64, &str); 1] = [(1, "0.4.0")];

/// Where the people of a repository sign in: the `[login]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    /// The client id of `oxabl-cache login`, written only when it differs from `client_id`.
    pub device_client_id: Option<&'a str>,
    /// The client id of `oxabl-cache join`, written only when it differs from `client_id`.
    pub loopback_client_id: Option<&'a str>,
}

impl<'a> Login<'a> {
    /// The table for the tenant's sign-in as `login-config` resolves each flow. A pending id is
    /// written, since the first sign-in with it completes it; a held id is left out, since a token
    /// for it opens nothing.
    pub fn of(config: &'a LoginConfig) -> Self {
        let usable = |client: &'a LoginClient| (client.state != FlowState::Held).then_some(client.client_id.as_str());
        let clients = config.clients.as_ref();

        Self {
            issuer: &config.issuer,
            client_id: &config.client_id,
            device_client_id: clients.and_then(|clients| usable(&clients.device)),
            loopback_client_id: clients.and_then(|clients| usable(&clients.loopback)),
        }
    }

    /// The `[login]` table's text. A flow key is written only when its id differs from
    /// `client_id`: a file without it means the same to every client, older ones included.
    pub fn table(&self) -> String {
        let mut text = format!(
            "[login]\nissuer = {}\nclient_id = {}\n",
            toml_string(self.issuer),
            toml_string(self.client_id),
        );
        let flows = [
            ("device_client_id", self.device_client_id),
            ("loopback_client_id", self.loopback_client_id),
        ];
        for (key, id) in flows {
            if let Some(id) = id.filter(|id| *id != self.client_id) {
                text.push_str(&format!("{key} = {}\n", toml_string(id)));
            }
        }

        text
    }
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
    /// The lowest format that holds what the file holds, so it never asks for a newer client than
    /// it needs. Every key the app writes is in format 1.
    pub fn format(&self) -> u64 {
        1
    }

    /// The first `oxabl-cache-client` release that reads the file's format.
    pub fn min_client(&self) -> &'static str {
        let format = self.format();
        INTRODUCED_IN
            .iter()
            .find(|(known, _)| *known == format)
            .map(|(_, release)| *release)
            .expect("the app writes only formats it knows")
    }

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
        let mut text = format_line(self.format());
        text.push_str(&format!(
            "server = {}\ntenant = {}\ncache = {}\nowner_keys = [{}]\nmin_roster_version = {}\n",
            toml_string(self.server.origin()),
            toml_string(self.tenant.as_str()),
            toml_string(self.cache.as_str()),
            keys.join(", "),
            self.roster_version.max(FIRST_ROSTER_VERSION),
        ));
        if let Some(login) = &self.login {
            text.push('\n');
            text.push_str(&login.table());
        }

        Some(text)
    }
}

/// The `format` line the file starts with: none for format 1, so the file stays readable by the
/// clients that predate the key.
fn format_line(format: u64) -> String {
    if format > 1 {
        format!("format = {format}\n")
    } else {
        String::new()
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
