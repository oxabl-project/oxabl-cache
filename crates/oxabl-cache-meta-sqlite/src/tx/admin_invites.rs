//! Invitations to become a tenant administrator.

use super::SqliteTx;
use crate::db::{DbResult, RowExt};
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::admin_invite::AdminInvite;
use oxabl_cache_core::ids::{InviteId, PrincipalId, TenantId};
use oxabl_cache_core::ports::metadata::AdminInvitesTx;
use rusqlite::{OptionalExtension, params};

const COLUMNS: &str = "invite_id, tenant_id, secret_hash, created_by, created_at, expires_at";

fn invite_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<AdminInvite> {
    Ok(AdminInvite {
        id: InviteId::from_bytes(row.blob(0)?),
        tenant: TenantId::from_bytes(row.blob(1)?),
        secret_hash: row.blob(2)?,
        created_by: PrincipalId::from_bytes(row.blob(3)?),
        created_at: row.get(4)?,
        expires_at: row.get(5)?,
    })
}

impl AdminInvitesTx for SqliteTx<'_> {
    fn insert_admin_invite(&mut self, invite: &AdminInvite) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(&format!(
                "INSERT INTO admin_invites ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (invite_id) DO NOTHING"
            ))
            .db()?
            .execute(params![
                invite.id.as_bytes().as_slice(),
                invite.tenant.as_bytes().as_slice(),
                invite.secret_hash.as_slice(),
                invite.created_by.as_bytes().as_slice(),
                invite.created_at,
                invite.expires_at,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn admin_invite(&self, tenant: &TenantId, id: &InviteId) -> Result<Option<AdminInvite>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM admin_invites WHERE tenant_id = ?1 AND invite_id = ?2"
            ))
            .db()?
            .query_row(
                params![tenant.as_bytes().as_slice(), id.as_bytes().as_slice()],
                invite_of,
            )
            .optional()
            .db()
    }

    fn pending_admin_invites(&self, tenant: &TenantId, now: i64) -> Result<Vec<AdminInvite>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM admin_invites WHERE tenant_id = ?1 AND expires_at > ?2
                 ORDER BY created_at, invite_id"
            ))
            .db()?;
        statement
            .query_map(params![tenant.as_bytes().as_slice(), now], invite_of)
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()
    }

    fn delete_admin_invite(&mut self, tenant: &TenantId, id: &InviteId) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached("DELETE FROM admin_invites WHERE tenant_id = ?1 AND invite_id = ?2")
            .db()?
            .execute(params![
                tenant.as_bytes().as_slice(),
                id.as_bytes().as_slice()
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn purge_admin_invites(&mut self, tenant: &TenantId, now: i64) -> Result<()> {
        self.conn
            .prepare_cached("DELETE FROM admin_invites WHERE tenant_id = ?1 AND expires_at <= ?2")
            .db()?
            .execute(params![tenant.as_bytes().as_slice(), now])
            .db()?;
        Ok(())
    }
}
