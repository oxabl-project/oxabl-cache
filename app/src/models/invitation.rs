use laravel::model::model;
use laravel::time::{Timestamp, ToSpan};
use sha2::{Digest, Sha256};

use super::Role;

/// How long an invitation link works.
pub const INVITATION_DAYS: i64 = 7;
/// Most invitations one organization has waiting at once.
pub const PENDING_INVITATIONS_MAX: usize = 50;
/// The link's token: 43 letters and digits, 256 bits.
pub const TOKEN_CHARS: usize = 43;

/// An invitation by email to join an organization with a role. The link's token is stored only as
/// its SHA-256, and works once, for seven days, until it is revoked or a resend replaces it.
#[model]
pub struct Invitation {
    pub id: i64,
    pub organization_id: i64,
    /// Lowercase.
    pub email: String,
    pub role: Role,
    #[serde(skip)]
    pub token_hash: String,
    pub invited_by: Option<i64>,
    pub expires_at: Timestamp,
    pub sent_at: Timestamp,
    pub accepted_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Invitation {
    /// A new token and the hash to store for it.
    pub fn new_token() -> (String, String) {
        let token = laravel::str::random(TOKEN_CHARS);
        let hash = Self::hash(&token);

        (token, hash)
    }

    /// The stored form of a token: lowercase hex of its SHA-256.
    pub fn hash(token: &str) -> String {
        Sha256::digest(token.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// When an invitation sent now stops working.
    pub fn expiry_from_now() -> Timestamp {
        (laravel::now() + INVITATION_DAYS.days()).into()
    }

    /// Not accepted, not revoked and not expired.
    pub fn is_pending(&self) -> bool {
        self.accepted_at.is_none() && self.revoked_at.is_none() && self.expires_at > Timestamp::from(laravel::now())
    }

    /// An email as invitations store and compare it.
    pub fn normalize(email: &str) -> String {
        email.trim().to_lowercase()
    }
}
