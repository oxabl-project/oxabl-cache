use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use oxabl_cache_crypto::{ExposeSecret, SecretString};
use oxabl_cache_format::TenantId;
use oxabl_cache_format::audience::{Claim, issued_to};

use crate::error::IdTokenError;

/// The audience of a workload token and of a sign-in at a tenant that sets no client id:
/// `oxabl-cache:<tenant>`.
pub(crate) fn audience(tenant: &TenantId) -> String {
    oxabl_cache_crypto::vault::default_client_id(tenant)
}

/// The audiences an ID token may carry: the tenant's default, which workload issuers mint for,
/// and the client ids of people's sign-ins: the one of the flow being checked, or every one the
/// repository pins for a token that came from elsewhere.
#[derive(Debug, Clone)]
pub(crate) struct Audiences {
    workload: String,
    client_ids: Vec<String>,
}

impl Audiences {
    pub fn new(tenant: &TenantId, client_ids: &[String]) -> Self {
        Self {
            workload: audience(tenant),
            client_ids: client_ids.to_vec(),
        }
    }

    /// The audience a CI system is asked to mint for.
    pub fn workload(&self) -> &str {
        &self.workload
    }

    /// Refuses a token minted for any other audience.
    pub fn check(&self, token: &SecretString) -> Result<(), IdTokenError> {
        let accepted = std::iter::once(self.workload.as_str())
            .chain(self.client_ids.iter().map(String::as_str));
        check_audience(token, &accepted.collect::<Vec<_>>())
    }
}

fn payload(token: &SecretString) -> Result<serde_json::Value, IdTokenError> {
    let mut parts = token.expose_secret().split('.');
    let (_, Some(payload), Some(_), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(IdTokenError::Malformed);
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| IdTokenError::Malformed)?;
    serde_json::from_slice(&bytes).map_err(|_| IdTokenError::Malformed)
}

/// A string claim of an ID token, read without checking the signature.
pub(crate) fn string_claim(
    token: &SecretString,
    name: &str,
) -> Result<Option<String>, IdTokenError> {
    Ok(payload(token)?
        .get(name)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned))
}

fn claim(value: Option<&serde_json::Value>) -> Claim<'_> {
    use serde_json::Value;
    match value {
        None => Claim::Absent,
        Some(Value::String(text)) => Claim::String(text),
        Some(Value::Array(list)) => list
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()
            .map_or(Claim::Other, Claim::Strings),
        Some(_) => Claim::Other,
    }
}

/// Refuses an ID token unless it was issued to one of `expected`, by the rule of
/// [`oxabl_cache_format::audience`]. The signature is the server's to check; this only keeps
/// a token minted for another audience from leaving the process.
pub(crate) fn check_audience(token: &SecretString, expected: &[&str]) -> Result<(), IdTokenError> {
    let claims = payload(token)?;
    issued_to(&claim(claims.get("aud")), &claim(claims.get("azp")), |id| {
        expected.contains(&id)
    })
    .map(|_| ())
    .ok_or(IdTokenError::AudienceMismatch)
}
