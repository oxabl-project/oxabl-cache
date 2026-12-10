//! Versioned schema migrations applied when the database is opened.

use crate::db::{DbResult, RowExt};
use oxabl_cache_core::domain::oidc::default_audience;
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::{Error, Result};
use rusqlite::{Connection, params};

/// Migrations in order; a version is never edited once released.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../schema/0001_init.sql")),
    (2, include_str!("../schema/0002_operator_tokens.sql")),
    (3, include_str!("../schema/0003_oidc.sql")),
    (4, include_str!("../schema/0004_gc_leader.sql")),
    (5, include_str!("../schema/0005_tombstones.sql")),
    (6, include_str!("../schema/0006_telemetry.sql")),
    (7, include_str!("../schema/0007_sign_in.sql")),
    (8, include_str!("../schema/0008_audiences.sql")),
    (9, include_str!("../schema/0009_operator_scopes.sql")),
    (10, include_str!("../schema/0010_admin_invites.sql")),
    (11, include_str!("../schema/0011_event_outbox.sql")),
    (12, include_str!("../schema/0012_webhooks.sql")),
    (13, include_str!("../schema/0013_sign_in_clients.sql")),
    (14, include_str!("../schema/0014_cache_own_quota.sql")),
];

/// The version whose rows [`default_audiences`] fills in.
const AUDIENCES_VERSION: i64 = 8;

/// The schema version this release writes.
pub const SCHEMA_VERSION: i64 = MIGRATIONS[MIGRATIONS.len() - 1].0;

/// Applies every migration newer than the database. A database written by a
/// newer release is refused rather than opened.
pub(crate) fn migrate(conn: &Connection, now: i64) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
        )",
    )
    .db()?;
    let current: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .db()?;
    let newest = MIGRATIONS.last().map_or(0, |(version, _)| *version);
    if current > newest {
        return Err(Error::unavailable(format!(
            "database schema version {current} is newer than this release knows ({newest})"
        )));
    }
    for (version, sql) in MIGRATIONS.iter().filter(|(version, _)| *version > current) {
        conn.execute_batch("BEGIN IMMEDIATE").db()?;
        let applied = conn.execute_batch(sql).and_then(|()| {
            if *version == AUDIENCES_VERSION {
                default_audiences(conn)?;
            }
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                (version, now),
            )
            .map(|_| ())
        });
        match applied {
            Ok(()) => conn.execute_batch("COMMIT").db()?,
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(Error::unavailable(format!(
                    "migration {version} failed: {error}"
                )));
            }
        }
    }
    Ok(())
}

/// Stores the default audience of every registered issuer, and makes it the client id of
/// every sign-in: the audience the server required before client ids existed.
fn default_audiences(conn: &Connection) -> rusqlite::Result<()> {
    let issuers: Vec<([u8; TenantId::LEN], String)> = conn
        .prepare("SELECT tenant_id, issuer FROM oidc_issuers")?
        .query_map([], |row| Ok((row.blob(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (tenant, issuer) in &issuers {
        let audience = default_audience(&TenantId::from_bytes(*tenant));
        conn.execute(
            "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES (?1, ?2, ?3)",
            params![tenant.as_slice(), issuer, audience],
        )?;
    }
    let tenants: Vec<[u8; TenantId::LEN]> = conn
        .prepare("SELECT tenant_id FROM tenant_sign_in")?
        .query_map([], |row| row.blob(0))?
        .collect::<rusqlite::Result<_>>()?;
    for tenant in &tenants {
        let audience = default_audience(&TenantId::from_bytes(*tenant));
        conn.execute(
            "UPDATE tenant_sign_in SET client_id = ?2 WHERE tenant_id = ?1",
            params![tenant.as_slice(), audience],
        )?;
    }
    Ok(())
}
