//! Owner vaults: an owner's sealed key file, stored opaquely so the owner can open it
//! from any browser.

/// The largest vault the server stores, in bytes.
pub const MAX_VAULT_BYTES: usize = 64 * 1024;

/// The first bytes of every age file. The server cannot read a vault; this only tells a
/// sealed vault from other bytes.
pub const AGE_HEADER: &[u8] = b"age-encryption.org/v1\n";

/// One principal's vault for one cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerVault {
    /// The sealed bytes, exactly as the client sent them.
    pub blob: Vec<u8>,
    /// The version, 1 for the first put and one more for each later put.
    pub version: u64,
    /// When it was last stored, unix seconds.
    pub updated_at: i64,
}
