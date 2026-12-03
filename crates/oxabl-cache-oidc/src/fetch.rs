//! The guarded HTTPS GET behind every discovery and key-set fetch.

use crate::settings::OidcSettings;
use oxabl_cache_egress::{Bytes, GuardedClient, Method};
use std::time::Duration;

/// Largest accepted response body.
pub(crate) const MAX_BODY: usize = 256 * 1024;
const TIME_BUDGET: Duration = Duration::from_secs(5);
const MAX_REDIRECTS: usize = 3;

/// A fetch that gave nothing; the cause is deliberately not carried to callers.
#[derive(Debug)]
pub(crate) struct FetchError;

/// Fetches issuer documents through the egress guard: the URL and every redirect are
/// vetted, the connection goes to the address that was checked, and size and time are
/// capped.
pub(crate) struct Fetcher {
    settings: OidcSettings,
    client: GuardedClient,
}

impl Fetcher {
    pub fn new(settings: OidcSettings) -> Result<Self, String> {
        let client = GuardedClient::builder()
            .allowed_private_ranges(settings.allowed_private_ranges.clone())
            .resolver(settings.resolver.clone())
            .extra_ca_pem(settings.extra_ca_pem.clone())
            .max_body(MAX_BODY)
            .timeout(TIME_BUDGET)
            .build()?;
        Ok(Self { settings, client })
    }

    pub fn settings(&self) -> &OidcSettings {
        &self.settings
    }

    /// GETs `url` and returns the body of a 200 answer.
    pub async fn get(&self, url: &str) -> Result<Bytes, FetchError> {
        tokio::time::timeout(TIME_BUDGET, self.follow(url))
            .await
            .map_err(|_| FetchError)?
    }

    async fn follow(&self, url: &str) -> Result<Bytes, FetchError> {
        let mut current = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let target = self.client.target(&current).map_err(|_| FetchError)?;
            let answer = self
                .client
                .send(
                    &target,
                    Method::GET,
                    &[("accept", "application/json")],
                    Bytes::new(),
                )
                .await
                .map_err(|_| FetchError)?;
            match answer.status {
                200 => return Ok(answer.body),
                301 | 302 | 303 | 307 | 308 => {
                    let location = answer.location.ok_or(FetchError)?;
                    current = target.join(&location).ok_or(FetchError)?;
                }
                _ => return Err(FetchError),
            }
        }
        Err(FetchError)
    }
}
