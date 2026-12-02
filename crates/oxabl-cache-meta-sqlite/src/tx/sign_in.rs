//! Access policies and the tenant's sign-in issuer.

use super::SqliteTx;
use crate::db::{DbResult, RowExt};
use oxabl_cache_core::domain::oidc::{AccessPolicy, ClaimCondition, SignIn, default_audience};
use oxabl_cache_core::domain::scope::{Grant, ScopeSet};
use oxabl_cache_core::ids::{CacheId, TenantId};
use oxabl_cache_core::ports::metadata::SignInTx;
use oxabl_cache_core::{Error, Result};
use rusqlite::{OptionalExtension, params};

fn policy_head(row: &rusqlite::Row<'_>) -> rusqlite::Result<AccessPolicy> {
    Ok(AccessPolicy {
        tenant: TenantId::from_bytes(row.blob(0)?),
        name: row.get(1)?,
        issuer: row.get(2)?,
        condition: ClaimCondition {
            claim: row.get(3)?,
            value_hash: row.blob(4)?,
        },
        grants: Vec::new(),
        created_at: row.get(5)?,
    })
}

const HEAD: &str =
    "SELECT tenant_id, name, issuer, claim, value_hash, created_at FROM access_policies";

impl SqliteTx<'_> {
    fn access_grants(&self, mut policy: AccessPolicy) -> Result<AccessPolicy> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT cache_id, scopes FROM access_policy_grants
                 WHERE tenant_id = ?1 AND name = ?2 ORDER BY cache_id",
            )
            .db()?;
        let rows = statement
            .query_map(
                params![policy.tenant.as_bytes().as_slice(), policy.name],
                |row| Ok((row.blob::<{ CacheId::LEN }>(0)?, row.get::<_, i64>(1)?)),
            )
            .db()?;
        for row in rows {
            let (cache, scopes) = row.db()?;
            let scopes = u8::try_from(scopes)
                .ok()
                .and_then(ScopeSet::from_bits)
                .ok_or_else(|| Error::internal("stored scopes are malformed"))?;
            policy.grants.push(Grant {
                cache: Some(CacheId::from_bytes(cache)),
                scopes,
            });
        }
        Ok(policy)
    }
}

impl SignInTx for SqliteTx<'_> {
    fn insert_access_policy(&mut self, policy: &AccessPolicy) -> Result<bool> {
        let tenant = policy.tenant.as_bytes().as_slice();
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO access_policies (tenant_id, name, issuer, claim, value_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (tenant_id, name) DO NOTHING",
            )
            .db()?
            .execute(params![
                tenant,
                policy.name,
                policy.issuer,
                policy.condition.claim,
                policy.condition.value_hash.as_slice(),
                policy.created_at,
            ])
            .db()?;
        if changed != 1 {
            return Ok(false);
        }
        for grant in &policy.grants {
            let cache = grant
                .cache
                .ok_or_else(|| Error::internal("an access grant names a cache"))?;
            self.conn
                .prepare_cached(
                    "INSERT INTO access_policy_grants (tenant_id, name, cache_id, scopes)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .db()?
                .execute(params![
                    tenant,
                    policy.name,
                    cache.as_bytes().as_slice(),
                    grant.scopes.bits()
                ])
                .db()?;
        }
        Ok(true)
    }

    fn access_policy_named(&self, tenant: &TenantId, name: &str) -> Result<Option<AccessPolicy>> {
        let found = self
            .conn
            .prepare_cached(&format!("{HEAD} WHERE tenant_id = ?1 AND name = ?2"))
            .db()?
            .query_row(params![tenant.as_bytes().as_slice(), name], policy_head)
            .optional()
            .db()?;
        found.map(|policy| self.access_grants(policy)).transpose()
    }

    fn access_policies_of(&self, tenant: &TenantId) -> Result<Vec<AccessPolicy>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!("{HEAD} WHERE tenant_id = ?1 ORDER BY name"))
            .db()?;
        let heads: Vec<AccessPolicy> = statement
            .query_map([tenant.as_bytes().as_slice()], policy_head)
            .db()?
            .collect::<rusqlite::Result<_>>()
            .db()?;
        heads
            .into_iter()
            .map(|policy| self.access_grants(policy))
            .collect()
    }

    fn delete_access_policy(&mut self, tenant: &TenantId, name: &str) -> Result<bool> {
        let tenant = tenant.as_bytes().as_slice();
        self.conn
            .execute(
                "DELETE FROM access_policy_grants WHERE tenant_id = ?1 AND name = ?2",
                params![tenant, name],
            )
            .db()?;
        let changed = self
            .conn
            .execute(
                "DELETE FROM access_policies WHERE tenant_id = ?1 AND name = ?2",
                params![tenant, name],
            )
            .db()?;
        Ok(changed == 1)
    }

    fn set_sign_in(&mut self, tenant: &TenantId, sign_in: Option<&SignIn>) -> Result<()> {
        let tenant = tenant.as_bytes().as_slice();
        match sign_in {
            Some(sign_in) => self
                .conn
                .execute(
                    "INSERT INTO tenant_sign_in (tenant_id, issuer, client_id) VALUES (?1, ?2, ?3)
                     ON CONFLICT (tenant_id) DO UPDATE
                     SET issuer = excluded.issuer, client_id = excluded.client_id",
                    params![tenant, sign_in.issuer, sign_in.client_id],
                )
                .db()?,
            None => self
                .conn
                .execute("DELETE FROM tenant_sign_in WHERE tenant_id = ?1", [tenant])
                .db()?,
        };
        Ok(())
    }

    fn sign_in(&self, tenant: &TenantId) -> Result<Option<SignIn>> {
        let found: Option<(String, Option<String>)> = self
            .conn
            .prepare_cached("SELECT issuer, client_id FROM tenant_sign_in WHERE tenant_id = ?1")
            .db()?
            .query_row([tenant.as_bytes().as_slice()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .db()?;
        Ok(found.map(|(issuer, client_id)| SignIn {
            issuer,
            client_id: client_id.unwrap_or_else(|| default_audience(tenant)),
        }))
    }
}
