use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const ID_BODY_CHARS: usize = 26;
const OWNER_KEY_BYTES: usize = 32;

/// Why a text is not the id or key it claims to be.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expected {0}")]
pub struct InvalidId(&'static str);

macro_rules! server_id {
    ($name:ident, $prefix:literal, $what:literal) => {
        #[doc = concat!("A ", $what, ": `", $prefix, "` and 26 lowercase Crockford base32 characters.")]
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = InvalidId;

            fn from_str(text: &str) -> Result<Self, InvalidId> {
                if is_server_id(text, $prefix) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(InvalidId(concat!(
                        "a ",
                        $what,
                        " (",
                        $prefix,
                        " and 26 base32 characters)"
                    )))
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

server_id!(TenantId, "t_", "tenant id");
server_id!(CacheId, "c_", "cache id");
server_id!(JoinRequestId, "j_", "join request id");
server_id!(EventId, "e_", "event id");

fn is_server_id(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|body| {
        body.len() == ID_BODY_CHARS && body.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'h' | b'j' | b'k' | b'm' | b'n' | b'p'..=b't' | b'v'..=b'z'))
    })
}

/// An owner's Ed25519 public key, as the server lists it: 64 lowercase hex characters.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OwnerKey([u8; OWNER_KEY_BYTES]);

impl OwnerKey {
    /// The `owner_keys` spelling of `.oxabl/cache.toml`: `ed25519:` and unpadded standard base64.
    pub fn to_cache_toml(&self) -> String {
        format!("ed25519:{}", STANDARD_NO_PAD.encode(self.0))
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl FromStr for OwnerKey {
    type Err = InvalidId;

    fn from_str(text: &str) -> Result<Self, InvalidId> {
        let invalid = InvalidId("an owner key (64 lowercase hex characters)");
        let digits = text.as_bytes();
        if digits.len() != OWNER_KEY_BYTES * 2 {
            return Err(invalid);
        }

        let mut key = [0u8; OWNER_KEY_BYTES];
        for (byte, [high, low]) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
            let high = hex_digit(*high).ok_or(invalid.clone())?;
            let low = hex_digit(*low).ok_or(invalid.clone())?;
            *byte = (high << 4) | low;
        }

        Ok(Self(key))
    }
}

fn hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

impl fmt::Debug for OwnerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for OwnerKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for OwnerKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A member's cache session token (`oxs_…`). It is never printed: `Debug` shows `[redacted]`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SessionToken(String);

impl SessionToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}
