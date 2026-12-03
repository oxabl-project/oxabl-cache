//! Single-use invitations to become a tenant administrator, and the event of a new one.

use crate::ids::{CredentialId, InviteId, PrincipalId, TenantId};

/// Hours an invitation stays valid unless its creator names another lifetime.
pub const DEFAULT_INVITE_HOURS: u32 = 24;
/// Hours an invitation may stay valid at most.
pub const MAX_INVITE_HOURS: u32 = 168;
/// Invitations one tenant may have pending at once.
pub const MAX_PENDING_INVITES: usize = 16;

/// A pending invitation; it is deleted when it is redeemed or revoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminInvite {
    /// The invitation id.
    pub id: InviteId,
    /// The tenant whose administrator the redeemer becomes.
    pub tenant: TenantId,
    /// SHA-256 of the 32-byte secret, the only form that is stored.
    pub secret_hash: [u8; 32],
    /// The administrator who created it.
    pub created_by: PrincipalId,
    /// Creation time, unix seconds.
    pub created_at: i64,
    /// The first second it is no longer valid, unix seconds.
    pub expires_at: i64,
}

/// How a principal became a tenant administrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminVia {
    /// By redeeming an invitation.
    Invite {
        /// The invitation.
        invite: InviteId,
        /// The administrator who created it.
        created_by: PrincipalId,
    },
    /// By an administrator's grant.
    Promotion {
        /// The administrator who granted it.
        by: PrincipalId,
    },
    /// By an operator that created the tenant with its first administrator.
    TenantCreation {
        /// The operator token's public id.
        operator: CredentialId,
    },
    /// By an operator, through the admins route.
    Operator {
        /// The operator token's public id.
        operator: CredentialId,
    },
}

/// A principal that became a tenant administrator. Every such binding is audited, and is
/// what the notice to the tenant's other administrators is sent from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminBound {
    /// The tenant.
    pub tenant: TenantId,
    /// The new administrator.
    pub principal: PrincipalId,
    /// How.
    pub via: AdminVia,
}
