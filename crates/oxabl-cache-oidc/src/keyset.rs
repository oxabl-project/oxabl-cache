//! Issuer key sets and endpoint origins: fetched through the guard, cached for at most
//! an hour.

use crate::fetch::Fetcher;
use crate::jwk::{Jwk, parse_jwks};
use oxabl_cache_core::ports::IssuerOrigins;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const MAX_AGE: Duration = Duration::from_secs(60 * 60);
const REFETCH_COOLDOWN: Duration = Duration::from_secs(1);

struct Cached {
    fetched: Instant,
    discovered: Arc<Discovered>,
}

/// What an issuer's discovery document and key set say.
pub(crate) struct Discovered {
    /// The keys of the key set; never empty.
    pub keys: Vec<Jwk>,
    /// The origins of the document's `token_endpoint` and `jwks_uri`.
    pub origins: IssuerOrigins,
}

/// Why keys could not be provided.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeysUnavailable;

/// Fetches the key sets of issuers and keeps each for at most an hour.
pub(crate) struct KeySets {
    fetcher: Arc<Fetcher>,
    entries: std::sync::Mutex<HashMap<String, Arc<Mutex<Option<Cached>>>>>,
}

/// The `scheme://host[:port]` of an http or https URL.
fn origin(url: Option<&str>) -> Option<String> {
    let url = url::Url::parse(url?).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let origin = url.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// Fetches discovery and the key set of an issuer, uncached.
pub(crate) async fn fetch_keys(
    fetcher: &Fetcher,
    issuer: &str,
) -> Result<Discovered, KeysUnavailable> {
    let discovery_url = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    let discovery = fetcher
        .get(&discovery_url)
        .await
        .map_err(|_| KeysUnavailable)?;
    let document: Value = serde_json::from_slice(&discovery).map_err(|_| KeysUnavailable)?;
    if document.get("issuer").and_then(Value::as_str) != Some(issuer) {
        return Err(KeysUnavailable);
    }
    let jwks_uri = document
        .get("jwks_uri")
        .and_then(Value::as_str)
        .ok_or(KeysUnavailable)?;
    let jwks = fetcher.get(jwks_uri).await.map_err(|_| KeysUnavailable)?;
    let origins = IssuerOrigins {
        token_endpoint: origin(document.get("token_endpoint").and_then(Value::as_str)),
        jwks_uri: origin(Some(jwks_uri)),
    };
    match parse_jwks(&jwks) {
        Some(keys) if !keys.is_empty() => Ok(Discovered { keys, origins }),
        _ => Err(KeysUnavailable),
    }
}

impl KeySets {
    pub fn new(fetcher: Arc<Fetcher>) -> Self {
        Self {
            fetcher,
            entries: std::sync::Mutex::default(),
        }
    }

    fn slot(&self, issuer: &str) -> Arc<Mutex<Option<Cached>>> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(entries.entry(issuer.to_owned()).or_default())
    }

    /// The issuer's keys and origins. A set older than an hour is refetched. A `kid` the
    /// cached set lacks refetches it once, unless it was fetched a moment ago. When the
    /// hour is up and the refetch fails there is nothing.
    pub async fn discovered(
        &self,
        issuer: &str,
        kid: Option<&str>,
    ) -> Result<Arc<Discovered>, KeysUnavailable> {
        let slot = self.slot(issuer);
        let mut cached = slot.lock().await;
        let usable = cached
            .as_ref()
            .is_some_and(|c| c.fetched.elapsed() < MAX_AGE);
        if usable {
            let held = cached.as_ref().expect("checked above");
            let known = kid.is_none_or(|kid| {
                held.discovered
                    .keys
                    .iter()
                    .any(|key| key.kid() == Some(kid))
            });
            if known || held.fetched.elapsed() < REFETCH_COOLDOWN {
                return Ok(Arc::clone(&held.discovered));
            }
        }
        match fetch_keys(&self.fetcher, issuer).await {
            Ok(discovered) => {
                let discovered = Arc::new(discovered);
                *cached = Some(Cached {
                    fetched: Instant::now(),
                    discovered: Arc::clone(&discovered),
                });
                Ok(discovered)
            }
            Err(failure) => {
                if !usable {
                    *cached = None;
                }
                match cached.as_ref() {
                    Some(held) if usable => Ok(Arc::clone(&held.discovered)),
                    _ => Err(failure),
                }
            }
        }
    }
}
