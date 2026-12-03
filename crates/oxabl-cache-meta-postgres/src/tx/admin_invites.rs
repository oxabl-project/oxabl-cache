//! Invitations to become a tenant administrator.

use super::{PgTx, RowExt, args};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::admin_invite::AdminInvite;
use oxabl_cache_core::ids::{InviteId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::AdminInvitesTx;
use tokio_postgres::Row;

const COLUMNS: &str = "invite_id, tenant_id, secret_hash, created_by, created_at, expires_at";

fn invite_of(row: &Row) -> Result<AdminInvite> {
    Ok(AdminInvite {
        id: InviteId::from_bytes(row.blob(0)?),
        tenant: TenantId::from_bytes(row.blob(1)?),
        secret_hash: row.blob(2)?,
        created_by: PrincipalId::from_bytes(row.blob(3)?),
        created_at: row.int(4)?,
        expires_at: row.int(5)?,
    })
}

impl AdminInvitesTx for PgTx<'_> {
    fn insert_admin_invite(&mut self, invite: &AdminInvite) -> Result<bool> {
        let changed = self.execute(
            &format!(
                "INSERT INTO admin_invites ({COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (invite_id) DO NOTHING"
            ),
            args![
                invite.id.as_bytes().as_slice(),
                invite.tenant.as_bytes().as_slice(),
                invite.secret_hash.as_slice(),
                invite.created_by.as_bytes().as_slice(),
                invite.created_at,
                invite.expires_at,
            ],
        )?;
        Ok(changed == 1)
    }

    fn admin_invite(&self, tenant: &TenantId, id: &InviteId) -> Result<Option<AdminInvite>> {
        self.query_opt(
            &format!("SELECT {COLUMNS} FROM admin_invites WHERE tenant_id = $1 AND invite_id = $2"),
            args![tenant.as_bytes().as_slice(), id.as_bytes().as_slice()],
        )?
        .as_ref()
        .map(invite_of)
        .transpose()
    }

    fn pending_admin_invites(&self, tenant: &TenantId, now: i64) -> Result<Vec<AdminInvite>> {
        self.query(
            &format!(
                "SELECT {COLUMNS} FROM admin_invites WHERE tenant_id = $1 AND expires_at > $2
                 ORDER BY created_at, invite_id"
            ),
            args![tenant.as_bytes().as_slice(), now],
        )?
        .iter()
        .map(invite_of)
        .collect()
    }

    fn delete_admin_invite(&mut self, tenant: &TenantId, id: &InviteId) -> Result<bool> {
        let changed = self.execute(
            "DELETE FROM admin_invites WHERE tenant_id = $1 AND invite_id = $2",
            args![tenant.as_bytes().as_slice(), id.as_bytes().as_slice()],
        )?;
        Ok(changed == 1)
    }

    fn purge_admin_invites(&mut self, tenant: &TenantId, now: i64) -> Result<()> {
        self.execute(
            "DELETE FROM admin_invites WHERE tenant_id = $1 AND expires_at <= $2",
            args![tenant.as_bytes().as_slice(), now],
        )?;
        Ok(())
    }
}
