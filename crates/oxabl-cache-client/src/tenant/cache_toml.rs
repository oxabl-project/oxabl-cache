//! The `.oxabl/cache.toml` that pins a cache, as the server's registered owner keys, the
//! cache's roster version and the tenant's sign-in describe it.

use reqwest::Method;
use serde::Deserialize;
use url::Url;

use super::{TenantAdmin, TenantError, parse};
use crate::config::{WRITTEN_FORMAT, format_line, owner_key_text};
use crate::login::{FlowState, SignInFlow};

/// The roster version a cache's first roster has.
const FIRST_ROSTER_VERSION: u64 = 1;

#[derive(Deserialize)]
struct OwnerKeys {
    owner_keys: Vec<String>,
}

#[derive(Deserialize)]
struct LoginConfig {
    issuer: String,
    client_id: String,
    #[serde(default)]
    clients: Option<FlowClients>,
}

/// The client ids of `login-config`'s `clients`; the secrets are never read here.
#[derive(Deserialize)]
struct FlowClients {
    device: FlowClient,
    loopback: FlowClient,
}

#[derive(Deserialize)]
struct FlowClient {
    client_id: String,
    state: FlowState,
}

impl LoginConfig {
    /// The `[login]` keys of a flow's own client id: only when it differs from `client_id`
    /// and no other tenant holds it.
    fn flow_keys(&self) -> Vec<(&'static str, &str)> {
        let Some(clients) = &self.clients else {
            return Vec::new();
        };
        [
            (SignInFlow::Device.key(), &clients.device),
            (SignInFlow::Loopback.key(), &clients.loopback),
        ]
        .into_iter()
        .filter(|(_, flow)| flow.client_id != self.client_id && flow.state != FlowState::Held)
        .map(|(key, flow)| (key, flow.client_id.as_str()))
        .collect()
    }
}

/// The text of a 64-digit hex public key as 32 bytes.
fn key_bytes(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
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
            control if control.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// The origin people's clients reach: an http or https address with a host and no
/// credentials, path, query or fragment.
fn origin(url: &Url) -> Result<String, TenantError> {
    let plain = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    if plain {
        Ok(url.origin().ascii_serialization())
    } else {
        Err(TenantError::Invalid(
            "the server address is an origin: http or https, a host, no path, query or fragment",
        ))
    }
}

impl TenantAdmin {
    /// The `.oxabl/cache.toml` for `cache`, with `public` as the address people's clients
    /// reach: the server's registered owner keys, the roster version it is at, and the
    /// tenant's sign-in as `[login]` when it has one, its client id included, and the own
    /// client id of the device and loopback flows when one differs and is not held.
    pub async fn cache_toml(&self, cache: &str, public: &Url) -> Result<String, TenantError> {
        let server = origin(public)?;
        let visible = self
            .me
            .caches
            .iter()
            .find(|c| c.id == cache)
            .ok_or(TenantError::Invalid("the tenant has no such cache"))?;
        let answer = self
            .send(
                Method::GET,
                &format!("/v1/tenant/caches/{cache}/owner-keys"),
                None,
            )
            .await?;
        let keys = parse::<OwnerKeys>(&answer)?
            .owner_keys
            .iter()
            .map(|hex| key_bytes(hex).map(|key| toml_string(&owner_key_text(&key))))
            .collect::<Option<Vec<_>>>()
            .ok_or(TenantError::Malformed)?;
        if keys.is_empty() {
            return Err(TenantError::Invalid(
                "the cache has no owner key, which no client could trust",
            ));
        }
        let mut text = format!(
            "{}server = {}\ntenant = {}\ncache = {}\nowner_keys = [{}]\nmin_roster_version = {}\n",
            format_line(WRITTEN_FORMAT),
            toml_string(&server),
            toml_string(&self.me.tenant),
            toml_string(cache),
            keys.join(", "),
            visible.roster_version.max(FIRST_ROSTER_VERSION),
        );
        if let Some(login) = self.login_config().await? {
            text.push_str(&format!(
                "\n[login]\nissuer = {}\nclient_id = {}\n",
                toml_string(&login.issuer),
                toml_string(&login.client_id),
            ));
            for (key, id) in login.flow_keys() {
                text.push_str(&format!("{key} = {}\n", toml_string(id)));
            }
        }
        Ok(text)
    }

    /// What `GET /v1/auth/login-config` says: `None` for a tenant without sign-in. Any other
    /// refusal is an error, so a file is never printed without a `[login]` it should have.
    async fn login_config(&self) -> Result<Option<LoginConfig>, TenantError> {
        let url = format!(
            "{}/v1/auth/login-config?tenant={}",
            self.wire.server, self.me.tenant
        );
        let response = self
            .wire
            .http
            .get(url)
            .timeout(super::TIMEOUT)
            .send()
            .await
            .map_err(|_| TenantError::Unreachable)?;
        match response.status().as_u16() {
            200 => {
                let bytes = response
                    .bytes()
                    .await
                    .map_err(|_| TenantError::Unreachable)?;
                if bytes.len() > super::BODY_CAP {
                    return Err(TenantError::Malformed);
                }
                Ok(Some(parse(&bytes)?))
            }
            404 => Ok(None),
            status => Err(TenantError::Refused {
                status,
                code: None,
                message: Some("login-config".to_owned()),
            }),
        }
    }
}
