//! Tenant rows.

use crate::db::{DbResult, RowExt, int};
use crate::tx::SqliteTx;
use oxabl_cache_core::Result;
use oxabl_cache_core::domain::tenant::{Tenant, TenantStatus};
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::ports::metadata::TenantsTx;
use rusqlite::{OptionalExtension, Row, params};

/// The columns [`tenant_of`] reads, in order.
pub(crate) const TENANT_COLUMNS: &str =
    "tenant_id, name, status, hard_bytes, egress_bytes, rate, burst, created_at, suspended_at";

/// A tenant row selected with [`TENANT_COLUMNS`].
pub(crate) fn tenant_of(row: &Row<'_>) -> rusqlite::Result<Tenant> {
    Ok(Tenant {
        id: TenantId::from_bytes(row.blob(0)?),
        name: row.get(1)?,
        status: if row.get::<_, i64>(2)? == 0 {
            TenantStatus::Active
        } else {
            TenantStatus::Suspended
        },
        hard_bytes: row.opt_unsigned(3)?,
        egress_bytes: row.opt_unsigned(4)?,
        rate: row.small(5)?,
        burst: row.small(6)?,
        created_at: row.get(7)?,
        suspended_at: row.get(8)?,
    })
}

impl TenantsTx for SqliteTx<'_> {
    fn tenant(&self, id: &TenantId) -> Result<Option<Tenant>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT {TENANT_COLUMNS} FROM tenants WHERE tenant_id = ?1 AND deleted_at IS NULL"
            ))
            .db()?
            .query_row([id.as_bytes().as_slice()], tenant_of)
            .optional()
            .db()
    }

    fn insert_tenant(&mut self, tenant: &Tenant) -> Result<bool> {
        let status = i64::from(tenant.status == TenantStatus::Suspended);
        let changed = self
            .conn
            .prepare_cached(&format!(
                "INSERT INTO tenants ({TENANT_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (tenant_id) DO NOTHING"
            ))
            .db()?
            .execute(params![
                tenant.id.as_bytes().as_slice(),
                tenant.name,
                status,
                tenant.hard_bytes.map(int),
                tenant.egress_bytes.map(int),
                tenant.rate,
                tenant.burst,
                tenant.created_at,
                tenant.suspended_at,
            ])
            .db()?;
        Ok(changed == 1)
    }

    fn set_tenant_status(
        &mut self,
        id: &TenantId,
        status: TenantStatus,
        suspended_at: Option<i64>,
    ) -> Result<bool> {
        let changed = self
            .conn
            .execute(
                "UPDATE tenants SET status = ?2, suspended_at = ?3
                 WHERE tenant_id = ?1 AND deleted_at IS NULL",
                params![
                    id.as_bytes().as_slice(),
                    i64::from(status == TenantStatus::Suspended),
                    suspended_at
                ],
            )
            .db()?;
        Ok(changed == 1)
    }

    fn tenant_bytes(&self, tenant: &TenantId) -> Result<(u64, u64)> {
        self.conn
            .prepare_cached(
                "SELECT COALESCE(SUM(live_bytes), 0), COALESCE(SUM(pending_bytes), 0)
                 FROM caches WHERE tenant_id = ?1 AND deleted_at IS NULL",
            )
            .db()?
            .query_row([tenant.as_bytes().as_slice()], |row| {
                Ok((row.unsigned(0)?, row.unsigned(1)?))
            })
            .db()
    }

    fn tenant_stored_bytes(&self, tenant: &TenantId) -> Result<u64> {
        self.conn
            .prepare_cached(
                "SELECT COALESCE(SUM(p.size), 0) FROM packs p
                 JOIN caches c ON c.cache_id = p.cache_id
                 WHERE c.tenant_id = ?1",
            )
            .db()?
            .query_row([tenant.as_bytes().as_slice()], |row| row.unsigned(0))
            .db()
    }

    fn cache_count(&self, tenant: &TenantId) -> Result<u64> {
        self.conn
            .prepare_cached(
                "SELECT COUNT(*) FROM caches WHERE tenant_id = ?1 AND deleted_at IS NULL",
            )
            .db()?
            .query_row([tenant.as_bytes().as_slice()], |row| row.unsigned(0))
            .db()
    }
}
