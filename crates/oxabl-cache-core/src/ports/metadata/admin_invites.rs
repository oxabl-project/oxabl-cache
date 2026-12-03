//! Invitations to become a tenant administrator.

use crate::domain::admin_invite::AdminInvite;
use crate::error::Result;
use crate::ids::{InviteId, TenantId};

/// Queries and writes of administrator invitations.
pub trait AdminInvitesTx {
    /// Inserts an invitation; `false` if the id exists.
    fn insert_admin_invite(&mut self, invite: &AdminInvite) -> Result<bool>;
    /// The tenant's invitation with this id, expired or not.
    fn admin_invite(&self, tenant: &TenantId, id: &InviteId) -> Result<Option<AdminInvite>>;
    /// The tenant's invitations still valid at `now`, oldest first.
    fn pending_admin_invites(&self, tenant: &TenantId, now: i64) -> Result<Vec<AdminInvite>>;
    /// Deletes an invitation; `false` if the tenant has none with this id.
    fn delete_admin_invite(&mut self, tenant: &TenantId, id: &InviteId) -> Result<bool>;
    /// Deletes the tenant's invitations no longer valid at `now`.
    fn purge_admin_invites(&mut self, tenant: &TenantId, now: i64) -> Result<()>;
}
