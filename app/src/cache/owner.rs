use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::Error;
use super::ids::JoinRequestId;

/// The largest sealed vault the server stores.
pub const VAULT_BYTES_MAX: usize = 65_536;
/// The largest roster the server stores.
pub const ROSTER_BYTES_MAX: usize = 1024 * 1024;
/// The largest join request list the owner worker reads in one message.
pub const JOIN_LIST_BYTES_MAX: usize = 1024 * 1024;

/// The caller's sealed owner vault. The server cannot open it.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredVault {
    pub version: u64,
    pub sealed: Vec<u8>,
    /// Unix seconds.
    pub updated_at: u64,
}

impl fmt::Debug for StoredVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredVault")
            .field("version", &self.version)
            .field("sealed_bytes", &self.sealed.len())
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

#[derive(Deserialize)]
struct RawVault {
    version: u64,
    vault: String,
    updated_at: u64,
}

impl StoredVault {
    pub(super) fn decode(body: &[u8]) -> Result<Self, Error> {
        let raw: RawVault = super::client::decode_json(body)?;
        let sealed = STANDARD
            .decode(&raw.vault)
            .ok()
            .filter(|sealed| !sealed.is_empty() && sealed.len() <= VAULT_BYTES_MAX)
            .ok_or_else(|| {
                Error::Malformed("vault: expected a sealed vault of at most 64 KiB in padded base64".into())
            })?;

        Ok(Self {
            version: raw.version,
            sealed,
            updated_at: raw.updated_at,
        })
    }
}

/// The answer to storing a vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct VaultWritten {
    pub version: u64,
    pub updated_at: u64,
}

/// The cache's signed `OXRS` roster and the version its `ETag` names.
#[derive(Clone, PartialEq, Eq)]
pub struct Roster {
    pub version: u64,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Roster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Roster")
            .field("version", &self.version)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Reads `"v<n>"`, the form of the roster's `ETag`.
pub(super) fn etag_version(etag: Option<&str>) -> Result<u64, Error> {
    etag.and_then(|tag| tag.strip_prefix("\"v"))
        .and_then(|rest| rest.strip_suffix('"'))
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(|| Error::Malformed("roster: expected an ETag of the form \"v<version>\"".into()))
}

/// A pending join request, with the fields a page may show. The server also sends the person's
/// raw ID token; this type has no field for it, so a page never holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub id: JoinRequestId,
    pub label: String,
    pub descriptor: String,
    pub created_at: u64,
}

/// The pending requests to show, and the server's list as JSON text for the owner worker.
#[derive(Clone, PartialEq, Eq)]
pub struct JoinBatch {
    pub requests: Vec<JoinRequest>,
    /// The server's `requests` array, unread, for the worker that verifies each ID token.
    pub forwarded: String,
}

impl fmt::Debug for JoinBatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinBatch")
            .field("requests", &self.requests)
            .field("forwarded_bytes", &self.forwarded.len())
            .finish()
    }
}

#[derive(Deserialize)]
struct RawBatch {
    requests: Vec<serde_json::Value>,
}

impl JoinBatch {
    pub(super) fn decode(body: &[u8]) -> Result<Self, Error> {
        let raw: RawBatch = super::client::decode_json(body)?;
        let requests = raw
            .requests
            .iter()
            .enumerate()
            .map(|(index, request)| {
                JoinRequest::deserialize(request)
                    .map_err(|error| Error::Malformed(format!("requests[{index}]: {error}")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let forwarded = serde_json::to_string(&raw.requests).map_err(|error| Error::Malformed(error.to_string()))?;
        if forwarded.len() > JOIN_LIST_BYTES_MAX {
            return Err(Error::Malformed(
                "requests: expected a list the owner worker can read".into(),
            ));
        }

        Ok(Self { requests, forwarded })
    }
}

/// An owner's decision on a join request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinDecision {
    Approved,
    Rejected,
}
