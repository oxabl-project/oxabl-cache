//! The wizard's input rules, the cache server's own: an issuer the server would refuse is refused
//! here first, with the reason.

use laravel::http::client::reqwest::Url;
use serde::Serialize;
use serde_json::{Map, Value};

const ISSUER_BYTES_MAX: usize = 2048;
const CLIENT_ID_BYTES_MAX: usize = 256;
const CLIENT_SECRET_BYTES_MAX: usize = 256;
/// The prefix of every tenant's default audience; a new tenant cannot name another's.
const AUDIENCE_PREFIX: &str = "oxabl-cache:";

/// Issuers whose accounts belong to many organizations, as the server lists them
/// (`SHARED_ISSUERS`). The operator may name more in `[oidc] shared_issuers`; the server then
/// answers `required_claim_needed`, which the wizard handles the same way.
pub const SHARED_ISSUERS: [&str; 5] = [
    "https://accounts.google.com",
    "https://gitlab.com",
    "https://token.actions.githubusercontent.com",
    "https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0",
    "https://sts.windows.net/9188040d-6c67-4c5b-b112-36a304b66dad/",
];

/// The hosts of the Entra ID clouds, and the paths whose discovery `issuer` is a template.
const ENTRA_HOSTS: [&str; 4] = [
    "login.microsoftonline.com",
    "login.microsoftonline.us",
    "login.partner.microsoftonline.cn",
    "login.chinacloudapi.cn",
];
const ENTRA_TEMPLATES: [&str; 2] = ["common", "organizations"];

pub const ISSUER_NOT_HTTPS: &str =
    "The issuer must be an https address: the cache server reads the identity provider over TLS only.";
pub const ISSUER_PORT: &str = "The issuer must have no port: the cache server connects to the identity provider on port \
                               443 only. Serve it on 443 and leave the port out of the address.";
pub const ISSUER_QUERY: &str = "The issuer has no query (?) or fragment (#): tokens name it exactly as typed here.";
pub const ISSUER_CREDENTIALS: &str = "The issuer has no user name or password in it.";
pub const ISSUER_SHAPE: &str = "The issuer is an https address of printable characters, up to 2048.";
pub const ISSUER_TEMPLATE: &str = "Entra ID's common and organizations issuers name no directory, and no token carries \
                                   them. Use https://login.microsoftonline.com/<Directory (tenant) ID>/v2.0.";
pub const CLIENT_ID_SHAPE: &str = "A client id is 1 to 256 printable ASCII characters, without spaces.";
pub const CLIENT_ID_RESERVED: &str = "Client ids that start with oxabl-cache: are reserved for the service.";
pub const CLIENT_SECRET_SHAPE: &str = "A client secret is 1 to 256 printable ASCII characters, without spaces.";

/// Why the cache server would refuse `issuer`, or `None` when it would take it. A trailing slash
/// is kept as typed: the server compares the token's `iss` with it exactly, and Auth0's has one.
pub fn issuer_refusal(issuer: &str) -> Option<&'static str> {
    if issuer.is_empty() || issuer.len() > ISSUER_BYTES_MAX || !issuer.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Some(ISSUER_SHAPE);
    }
    let Some(rest) = issuer.strip_prefix("https://") else {
        return Some(ISSUER_NOT_HTTPS);
    };
    if issuer.contains(['?', '#']) {
        return Some(ISSUER_QUERY);
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Some(ISSUER_CREDENTIALS);
    }
    if authority.contains(':') {
        return Some(ISSUER_PORT);
    }
    let Ok(url) = Url::parse(issuer) else {
        return Some(ISSUER_SHAPE);
    };
    if url.host_str().is_none_or(str::is_empty) {
        return Some(ISSUER_SHAPE);
    }
    if is_template(&url) {
        return Some(ISSUER_TEMPLATE);
    }

    None
}

fn is_template(url: &Url) -> bool {
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let first = url
        .path_segments()
        .and_then(|mut segments| segments.next())
        .unwrap_or_default();

    ENTRA_HOSTS.contains(&host.as_str()) && ENTRA_TEMPLATES.contains(&first.to_ascii_lowercase().as_str())
}

/// Why the cache server would refuse `client_id` for a new tenant, or `None`.
pub fn client_id_refusal(client_id: &str) -> Option<&'static str> {
    let printable = !client_id.is_empty()
        && client_id.len() <= CLIENT_ID_BYTES_MAX
        && client_id.bytes().all(|byte| byte.is_ascii_graphic());
    if !printable {
        return Some(CLIENT_ID_SHAPE);
    }

    client_id.starts_with(AUDIENCE_PREFIX).then_some(CLIENT_ID_RESERVED)
}

/// Why the cache server would refuse a flow client's secret, or `None`. The reason never repeats
/// the secret.
pub fn client_secret_refusal(secret: &str) -> Option<&'static str> {
    let printable = !secret.is_empty()
        && secret.len() <= CLIENT_SECRET_BYTES_MAX
        && secret.bytes().all(|byte| byte.is_ascii_graphic());

    (!printable).then_some(CLIENT_SECRET_SHAPE)
}

/// Whether the issuer is shared by many organizations. Case and a trailing slash do not matter.
pub fn is_shared(issuer: &str) -> bool {
    let wanted = comparable(issuer);

    SHARED_ISSUERS.iter().any(|shared| comparable(shared) == wanted)
}

fn comparable(url: &str) -> String {
    url.trim_end_matches('/').to_ascii_lowercase()
}

/// The origin of `issuer`, for the wizard page's `connect-src`.
pub fn issuer_origin(issuer: &str) -> Option<String> {
    let url = Url::parse(issuer).ok()?;

    (url.scheme() == "https").then(|| url.origin().ascii_serialization())
}

/// The origin of a token endpoint the browser read from the issuer's discovery document: https on
/// port 443, without credentials, or `None`.
pub fn token_endpoint_origin(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let plain = url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| !host.is_empty());

    plain.then(|| url.origin().ascii_serialization())
}

/// Claims the protocol sets, which no access policy uses.
const PROTOCOL_CLAIMS: [&str; 18] = [
    "iss",
    "sub",
    "aud",
    "azp",
    "exp",
    "iat",
    "nbf",
    "auth_time",
    "nonce",
    "at_hash",
    "c_hash",
    "s_hash",
    "jti",
    "uti",
    "sid",
    "typ",
    "acr",
    "amr",
];
const PREVIEW_CLAIMS_MAX: usize = 64;
const PREVIEW_VALUES_MAX: usize = 32;
const PREVIEW_VALUE_CHARS_MAX: usize = 256;

/// One claim of the preview token that an access policy could name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreviewClaim {
    pub name: String,
    /// The value, or the members of an array.
    pub values: Vec<String>,
    pub is_array: bool,
}

/// What the preview shows of the token's claims: top-level strings and arrays of strings, which a
/// policy can match, and the names of nested claims, which it cannot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ClaimsPreview {
    pub usable: Vec<PreviewClaim>,
    pub nested: Vec<String>,
}

impl ClaimsPreview {
    pub fn of(claims: &Map<String, Value>) -> Self {
        let mut preview = Self::default();
        for (name, value) in claims {
            if PROTOCOL_CLAIMS.contains(&name.as_str()) || preview.usable.len() >= PREVIEW_CLAIMS_MAX {
                continue;
            }
            match value {
                Value::String(text) => preview.usable.push(PreviewClaim {
                    name: name.clone(),
                    values: vec![shortened(text)],
                    is_array: false,
                }),
                Value::Array(items) if items.iter().all(Value::is_string) => preview.usable.push(PreviewClaim {
                    name: name.clone(),
                    values: items
                        .iter()
                        .filter_map(Value::as_str)
                        .take(PREVIEW_VALUES_MAX)
                        .map(shortened)
                        .collect(),
                    is_array: true,
                }),
                Value::Object(_) => preview.nested.push(name.clone()),
                _ => {}
            }
        }

        preview
    }
}

fn shortened(text: &str) -> String {
    text.chars().take(PREVIEW_VALUE_CHARS_MAX).collect()
}

/// The claims that can restrict a shared issuer to one organization: top-level strings of the
/// token, with the ones that usually name an organization first.
pub fn organization_claims(claims: &Map<String, Value>) -> Vec<String> {
    const SUGGESTED: [&str; 2] = ["hd", "tid"];
    let mut names: Vec<String> = claims
        .iter()
        .filter(|(name, value)| value.is_string() && !PROTOCOL_CLAIMS.contains(&name.as_str()))
        .map(|(name, _)| name.clone())
        .collect();
    names.sort_by_key(|name| !SUGGESTED.contains(&name.as_str()));

    names
}
