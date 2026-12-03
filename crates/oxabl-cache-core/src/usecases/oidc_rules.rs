//! Shared input rules of issuers, client ids and policies.

use crate::domain::oidc::{AUDIENCE_PREFIX, SHARED_ISSUERS, default_audience};
use crate::error::{Error, Result};
use crate::ids::TenantId;

const MAX_CLAIM_NAME: usize = 128;
const MAX_ISSUER_BYTES: usize = 2048;
const MAX_CLIENT_ID_BYTES: usize = 256;

/// The hosts of the Entra ID clouds.
const ENTRA_HOSTS: [&str; 4] = [
    "login.microsoftonline.com",
    "login.microsoftonline.us",
    "login.partner.microsoftonline.cn",
    "login.chinacloudapi.cn",
];

/// The Entra ID paths whose discovery `issuer` is a template with `{tenantid}` in it.
const ENTRA_TEMPLATES: [&str; 2] = ["common", "organizations"];

/// A claim name is printable ASCII without spaces.
pub(crate) fn check_claim_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > MAX_CLAIM_NAME || !name.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Error::bad_request(
            "a claim name is 1 to 128 printable ASCII characters",
        ));
    }
    Ok(())
}

/// An issuer is a URL of printable ASCII, and not one of the Entra ID issuers that name
/// no tenant: tokens never carry their templated `issuer`, so none would verify.
pub(crate) fn check_issuer_url(url: &str) -> Result<()> {
    if url.is_empty() || url.len() > MAX_ISSUER_BYTES || !url.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(Error::bad_request(
            "the issuer is a URL of printable characters",
        ));
    }
    if entra_template(url) {
        return Err(Error::bad_request(
            "the Entra ID common and organizations issuers name no tenant; register \
             https://login.microsoftonline.com/<tenant id>/v2.0",
        ));
    }
    Ok(())
}

fn entra_template(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower.split_once("://").map(|(_, rest)| rest) else {
        return false;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host).trim_end_matches('.');
    let first = path.split(['/', '?', '#']).next().unwrap_or("");
    ENTRA_HOSTS.contains(&host) && ENTRA_TEMPLATES.contains(&first)
}

/// A client id is printable ASCII. The default-audience prefix belongs to each tenant's
/// own default, so a tenant may name its own and no other.
pub(crate) fn check_client_id(tenant: &TenantId, client_id: &str) -> Result<()> {
    let printable = !client_id.is_empty()
        && client_id.len() <= MAX_CLIENT_ID_BYTES
        && client_id.bytes().all(|b| b.is_ascii_graphic());
    if !printable {
        return Err(Error::bad_request(
            "a client id is 1 to 256 printable ASCII characters",
        ));
    }
    if client_id.starts_with(AUDIENCE_PREFIX) && client_id != default_audience(tenant) {
        return Err(Error::bad_request(
            "the oxabl-cache: prefix is reserved for the tenant's own default audience",
        ));
    }
    Ok(())
}

/// Whether the issuer is shared by many organizations: built in, or named by the operator.
/// Case and trailing slashes do not matter.
pub(crate) fn is_shared_issuer(url: &str, configured: &[String]) -> bool {
    let wanted = comparable(url);
    SHARED_ISSUERS
        .iter()
        .copied()
        .chain(configured.iter().map(String::as_str))
        .any(|shared| comparable(shared) == wanted)
}

fn comparable(url: &str) -> String {
    url.trim_end_matches('/').to_ascii_lowercase()
}
