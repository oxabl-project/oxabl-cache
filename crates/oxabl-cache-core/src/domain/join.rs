//! Requests to join a cache's roster, filed by a signed-in person's device.

use crate::ids::{CacheId, JoinRequestId, PrincipalId, TenantId};

/// Where a join request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinState {
    /// Waiting for an owner's client to decide.
    Pending,
    /// An owner added the device to the roster.
    Approved,
    /// An owner refused it.
    Rejected,
}

impl JoinState {
    /// The protocol name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    /// Parses a protocol name.
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Pending, Self::Approved, Self::Rejected]
            .into_iter()
            .find(|state| state.name() == name)
    }

    /// The stored code.
    pub const fn code(self) -> i64 {
        match self {
            Self::Pending => 0,
            Self::Approved => 1,
            Self::Rejected => 2,
        }
    }

    /// Reads a stored code.
    pub fn from_code(code: i64) -> Option<Self> {
        [Self::Pending, Self::Approved, Self::Rejected]
            .into_iter()
            .find(|state| state.code() == code)
    }
}

/// One device asking to be added to a cache's roster. The server stores what the
/// person's client sent; an owner's client verifies the ID token itself before it
/// trusts anything here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    /// The request id.
    pub id: JoinRequestId,
    /// The tenant.
    pub tenant: TenantId,
    /// The cache.
    pub cache: CacheId,
    /// The user who filed it.
    pub principal: PrincipalId,
    /// The user's label.
    pub label: String,
    /// The device's public member descriptor.
    pub descriptor: String,
    /// The ID token whose `nonce` binds the descriptor to the sign-in.
    pub id_token: String,
    /// Filing time, unix seconds.
    pub created_at: i64,
    /// Where it stands.
    pub state: JoinState,
    /// When it was decided, unix seconds.
    pub decided_at: Option<i64>,
}
