//! What the device grant and the loopback code grant share: PKCE S256 and the scopes.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use super::LoginError;

/// An issuer gives `preferred_username` and `email` for these.
pub(super) const SCOPE: &str = "openid profile email";

pub(super) fn random_text(bytes: usize) -> Result<String, LoginError> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).map_err(|_| LoginError::Protocol("no randomness"))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// A fresh verifier of 43 characters and its S256 challenge.
pub(super) fn pair() -> Result<(String, String), LoginError> {
    let verifier = random_text(32)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    Ok((verifier, challenge))
}
