use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

use super::{Api, ApiError};
use crate::progress::Progress;

const BODY_CAP: usize = 128 * 1024;

#[derive(Deserialize)]
struct Stored {
    version: u64,
}

impl Api {
    /// The version of this principal's owner vault for the cache, or `None` while it has none.
    pub async fn vault_version(&self) -> Result<Option<u64>, ApiError> {
        let progress = Progress::new();
        match self.call(&progress, |c| c.get(self.url("/vault"))).await {
            Ok(response) => {
                let bytes =
                    super::body::read_capped(response, BODY_CAP, &progress, &self.counters).await?;
                serde_json::from_slice::<Stored>(&bytes)
                    .map(|stored| Some(stored.version))
                    .map_err(|_| ApiError::Malformed)
            }
            Err(e) if e.status() == Some(404) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Stores a sealed owner vault as `version`, which must be the current version plus one.
    pub async fn put_vault(&self, version: u64, sealed: &[u8]) -> Result<(), ApiError> {
        let body = serde_json::json!({ "version": version, "vault": STANDARD.encode(sealed) });
        self.call(&Progress::new(), |c| c.put(self.url("/vault")).json(&body))
            .await
            .map(|_| ())
    }
}
