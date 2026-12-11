//! Versioned schema migrations, applied at startup under an advisory lock so that
//! nodes starting together migrate once.

use crate::error::DbResult;
use crate::lock::migration_key;
use crate::pool::Conn;
use oxabl_cache_core::domain::oidc::default_audience;
use oxabl_cache_core::ids::TenantId;
use oxabl_cache_core::{Error, Result};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Applies every migration newer than the database in one transaction. A
/// database written by a newer release is refused rather than used.
pub(crate) async fn migrate(conn: &Conn) -> Result<()> {
    let client = &conn.client;
    client
        .batch_execute(&format!(
            "BEGIN; SELECT pg_advisory_xact_lock({}); \
             CREATE TABLE IF NOT EXISTS schema_migrations (
                 version BIGINT PRIMARY KEY,
                 applied_at BIGINT NOT NULL
             )",
            migration_key()
        ))
        .await
        .db()?;
    match apply(conn).await {
        Ok(()) => client.batch_execute("COMMIT").await.db(),
        Err(error) => {
            let _ = client.batch_execute("ROLLBACK").await;
            Err(error)
        }
    }
}

async fn apply(conn: &Conn) -> Result<()> {
    let client = &conn.client;
    let current: i64 = client
        .query_one(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            &[],
        )
        .await
        .db()?
        .try_get(0)
        .db()?;
    let newest = MIGRATIONS.last().map_or(0, |(version, _)| *version);
    if current > newest {
        return Err(Error::unavailable(format!(
            "database schema version {current} is newer than this release knows ({newest})"
        )));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        });
    for (version, sql) in MIGRATIONS.iter().filter(|(version, _)| *version > current) {
        client
            .batch_execute(sql)
            .await
            .map_err(|error| Error::unavailable(format!("migration {version} failed: {error}")))?;
        if *version == AUDIENCES_VERSION {
            default_audiences(conn).await.map_err(|error| {
                Error::unavailable(format!("migration {version} failed: {error}"))
            })?;
        }
        client
            .execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES ($1, $2)",
                &[version, &now],
            )
            .await
            .db()?;
    }
    Ok(())
}

fn tenant_of(bytes: &[u8]) -> std::result::Result<TenantId, String> {
    TenantId::from_slice(bytes).ok_or_else(|| "a stored tenant id is malformed".to_owned())
}

/// Stores the default audience of every registered issuer, and makes it the client id of
/// every sign-in: the audience the server required before client ids existed.
async fn default_audiences(conn: &Conn) -> std::result::Result<(), String> {
    let client = &conn.client;
    let text = |error: tokio_postgres::Error| error.to_string();
    let issuers = client
        .query("SELECT tenant_id, issuer FROM oidc_issuers", &[])
        .await
        .map_err(text)?;
    for row in &issuers {
        let tenant: &[u8] = row.try_get(0).map_err(text)?;
        let issuer: &str = row.try_get(1).map_err(text)?;
        let audience = default_audience(&tenant_of(tenant)?);
        client
            .execute(
                "INSERT INTO oidc_audiences (tenant_id, issuer, audience) VALUES ($1, $2, $3)",
                &[&tenant, &issuer, &audience],
            )
            .await
            .map_err(text)?;
    }
    let sign_ins = client
        .query("SELECT tenant_id FROM tenant_sign_in", &[])
        .await
        .map_err(text)?;
    for row in &sign_ins {
        let tenant: &[u8] = row.try_get(0).map_err(text)?;
        let audience = default_audience(&tenant_of(tenant)?);
        client
            .execute(
                "UPDATE tenant_sign_in SET client_id = $2 WHERE tenant_id = $1",
                &[&tenant, &audience],
            )
            .await
            .map_err(text)?;
    }
    Ok(())
}
