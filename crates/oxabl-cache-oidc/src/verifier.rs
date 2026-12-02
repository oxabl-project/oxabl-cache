//! The `IdentityVerifier` of the server.

use crate::fetch::Fetcher;
use crate::jwk::Jwk;
use crate::keyset::{KeySets, fetch_keys};
use crate::settings::OidcSettings;
use crate::token::{self, audience_in, claims_hold, issued_at, member_claims, scalar_claims};
use oxabl_cache_core::domain::oidc::Issuer;
use oxabl_cache_core::ports::{IdentityVerifier, IssuerOrigins, VerifiedIdentity};
use oxabl_cache_core::{Error, Result};
use serde_json::Value;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const REFUSED: &str = "the issuer could not be verified";

/// Verifies OIDC ID tokens against tenant issuer allowlists, with every key fetch
/// guarded against server-side request forgery.
pub struct OidcVerifier {
    fetcher: Arc<Fetcher>,
    keys: KeySets,
}

impl OidcVerifier {
    /// Builds a verifier; fails when the extra CA file does not parse.
    pub fn new(settings: OidcSettings) -> std::result::Result<Self, String> {
        let fetcher = Arc::new(Fetcher::new(settings)?);
        Ok(Self {
            keys: KeySets::new(Arc::clone(&fetcher)),
            fetcher,
        })
    }

    fn allowed(&self, issuer: &str) -> bool {
        let list = &self.fetcher.settings().issuer_allowlist;
        list.is_empty() || list.iter().any(|allowed| allowed == issuer)
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

fn signed_by(keys: &[Jwk], parsed: &token::Parsed<'_>) -> bool {
    let candidates: Vec<&Jwk> = keys
        .iter()
        .filter(|key| key.fits(parsed.algorithm))
        .collect();
    let chosen: Vec<&Jwk> = match parsed.kid.as_deref() {
        Some(kid) => candidates
            .into_iter()
            .filter(|key| key.kid() == Some(kid))
            .collect(),
        None if candidates.len() == 1 => candidates,
        None => Vec::new(),
    };
    chosen
        .iter()
        .any(|key| key.verify(parsed.signed.as_bytes(), &parsed.signature))
}

impl IdentityVerifier for OidcVerifier {
    async fn verify(&self, issuers: &[Issuer], id_token: &str) -> Result<VerifiedIdentity> {
        let parsed = token::parse(id_token).ok_or(Error::Unauthenticated)?;
        let trusted = parsed
            .claims
            .get("iss")
            .and_then(Value::as_str)
            .and_then(|iss| issuers.iter().find(|known| known.url == iss))
            .filter(|known| self.allowed(&known.url))
            .ok_or(Error::Unauthenticated)?;
        let discovered = self
            .keys
            .discovered(&trusted.url, parsed.kid.as_deref())
            .await
            .map_err(|_| Error::unavailable("issuer keys are unavailable"))?;
        if !signed_by(&discovered.keys, &parsed) {
            return Err(Error::Unauthenticated);
        }
        if !claims_hold(&parsed.claims, &trusted.url, now()) {
            return Err(Error::Unauthenticated);
        }
        let audience = audience_in(&parsed.claims, &trusted.audiences)
            .ok_or(Error::Unauthenticated)?
            .to_owned();
        let issued_at = issued_at(&parsed.claims).ok_or(Error::Unauthenticated)?;
        let subject = parsed
            .claims
            .get("sub")
            .and_then(Value::as_str)
            .filter(|sub| !sub.is_empty())
            .ok_or(Error::Unauthenticated)?
            .to_owned();
        Ok(VerifiedIdentity {
            issuer: trusted.url.clone(),
            subject,
            audience,
            issued_at,
            claims: scalar_claims(&parsed.claims),
            members: member_claims(&parsed.claims),
        })
    }

    async fn issuer_origins(&self, issuer: &str) -> Option<IssuerOrigins> {
        if !self.allowed(issuer) {
            return None;
        }
        let discovered = self.keys.discovered(issuer, None).await.ok()?;
        Some(discovered.origins.clone())
    }

    async fn probe_issuer(&self, issuer: &str) -> Result<()> {
        if !self.allowed(issuer) {
            return Err(Error::bad_request(REFUSED));
        }
        fetch_keys(&self.fetcher, issuer)
            .await
            .map(|_| ())
            .map_err(|_| Error::bad_request(REFUSED))
    }
}
