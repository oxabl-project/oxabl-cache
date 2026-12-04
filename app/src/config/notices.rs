use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use laravel::config::Section;

/// The shortest signing secret, as the cache server's `[notify]` section requires.
pub const EVENTS_SECRET_MIN_CHARS: usize = 32;

/// The receiver of the cache server's event sink (`POST /hooks/cache`).
#[derive(Debug, Clone, Section)]
pub struct CacheEvents {
    /// The server's `[notify]` secret. Without it, or shorter than 32 characters, the hook
    /// answers 503 and stores nothing.
    #[env("CACHE_EVENTS_SECRET")]
    pub secret: Option<EventsSecret>,

    /// The secret before a rotation, also accepted while the server still signs with it.
    #[env("CACHE_EVENTS_PREVIOUS_SECRET")]
    pub previous_secret: Option<EventsSecret>,

    /// Requests to the hook from one address in a minute. The server posts at most one batch
    /// every 5 s, and retries back off.
    #[env("CACHE_EVENTS_PER_MINUTE", default = 60)]
    pub per_minute: u32,
}

impl CacheEvents {
    /// The keys a signature may be made with: the secret, then the previous one. Empty when the
    /// secret is unset or too short; then the hook is not set up, whatever the previous one is.
    pub fn keys(&self) -> Vec<Vec<u8>> {
        let key = |secret: &Option<EventsSecret>| {
            secret
                .as_ref()
                .map(|secret| secret.0.as_bytes().to_vec())
                .filter(|key| key.len() >= EVENTS_SECRET_MIN_CHARS)
        };
        match key(&self.secret) {
            Some(current) => [Some(current), key(&self.previous_secret)]
                .into_iter()
                .flatten()
                .collect(),
            None => Vec::new(),
        }
    }
}

/// The event sink's signing secret. It is never printed: `Debug` shows `[redacted]`, and reading
/// it never fails, so a configuration error cannot echo it. A final line break is not part of it,
/// as the server reads it.
#[derive(Clone, PartialEq, Eq)]
pub struct EventsSecret(String);

impl FromStr for EventsSecret {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Self, Infallible> {
        Ok(Self(text.trim_end_matches(['\r', '\n']).to_owned()))
    }
}

impl fmt::Debug for EventsSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
