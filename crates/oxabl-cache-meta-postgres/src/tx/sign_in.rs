//! Access policies and the tenant's sign-in issuer.

use super::{PgTx, RowExt, args};
use oxabl_cache_core::domain::oidc::{AccessPolicy, ClaimCondition, SignIn, default_audience};
use oxabl_cache_core::domain::scope::{Grant, ScopeSet};
use oxabl_cache_core::ids::{CacheId, TenantId};
use oxabl_cache_core::ports::metadata::SignInTx;
use oxabl_cache_core::{Error, Result};
use tokio_postgres::Row;

fn policy_head(row: &Row) -> Result<AccessPolicy> {
    Ok(AccessPolicy {
        tenant: TenantId::from_bytes(row.blob(0)?),
        name: row.text(1)?,
        issuer: row.text(2)?,
        condition: ClaimCondition {
            claim: row.text(3)?,
            value_hash: row.blob(4)?,
        },
        grants: Vec::new(),
        created_at: row.int(5)?,
    })
}

const HEAD: &str =
    "SELECT tenant_id, name, issuer, claim, value_hash, created_at FROM access_policies";

impl PgTx<'_> {
    fn access_grants(&self, mut policy: AccessPolicy) -> Result<AccessPolicy> {
        let rows = self.query(
            "SELECT cache_id, scopes FROM access_policy_grants
             WHERE tenant_id = $1 AND name = $2 ORDER BY cache_id",
            args![policy.tenant.as_bytes().as_slice(), policy.name],
        )?;
        for row in rows {
            let scopes = u8::try_from(row.int(1)?)
                .ok()
                .and_then(ScopeSet::from_bits)
                .ok_or_else(|| Error::internal("stored scopes are malformed"))?;
            policy.grants.push(Grant {
                cache: Some(CacheId::from_bytes(row.blob(0)?)),
                scopes,
            });
        }
        Ok(policy)
    }
}

impl SignInTx for PgTx<'_> {
    fn insert_access_policy(&mut self, policy: &AccessPolicy) -> Result<bool> {
        let tenant = policy.tenant.as_bytes().as_slice();
        let changed = self.execute(
            "INSERT INTO access_policies (tenant_id, name, issuer, claim, value_hash, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (tenant_id, name) DO NOTHING",
            args![
                tenant,
                policy.name,
                policy.issuer,
                policy.condition.claim,
                policy.condition.value_hash.as_slice(),
                policy.created_at,
            ],
        )?;
        if changed != 1 {
            return Ok(false);
        }
        for grant in &policy.grants {
            let cache = grant
                .cache
                .ok_or_else(|| Error::internal("an access grant names a cache"))?;
            self.execute(
                "INSERT INTO access_policy_grants (tenant_id, name, cache_id, scopes)
                 VALUES ($1, $2, $3, $4)",
                args![
                    tenant,
                    policy.name,
                    cache.as_bytes().as_slice(),
                    i64::from(grant.scopes.bits())
                ],
            )?;
        }
        Ok(true)
    }

    fn access_policy_named(&self, tenant: &TenantId, name: &str) -> Result<Option<AccessPolicy>> {
        self.query_opt(
            &format!("{HEAD} WHERE tenant_id = $1 AND name = $2"),
            args![tenant.as_bytes().as_slice(), name],
        )?
        .map(|row| self.access_grants(policy_head(&row)?))
        .transpose()
    }

    fn access_policies_of(&self, tenant: &TenantId) -> Result<Vec<AccessPolicy>> {
        self.query(
            &format!("{HEAD} WHERE tenant_id = $1 ORDER BY name"),
            args![tenant.as_bytes().as_slice()],
        )?
        .iter()
        .map(|row| self.access_grants(policy_head(row)?))
        .collect()
    }

    fn delete_access_policy(&mut self, tenant: &TenantId, name: &str) -> Result<bool> {
        let tenant = tenant.as_bytes().as_slice();
        self.execute(
            "DELETE FROM access_policy_grants WHERE tenant_id = $1 AND name = $2",
            args![tenant, name],
        )?;
        let changed = self.execute(
            "DELETE FROM access_policies WHERE tenant_id = $1 AND name = $2",
            args![tenant, name],
        )?;
        Ok(changed == 1)
    }

    fn set_sign_in(&mut self, tenant: &TenantId, sign_in: Option<&SignIn>) -> Result<()> {
        let tenant = tenant.as_bytes().as_slice();
        match sign_in {
            Some(sign_in) => self.execute(
                "INSERT INTO tenant_sign_in (tenant_id, issuer, client_id) VALUES ($1, $2, $3)
                 ON CONFLICT (tenant_id) DO UPDATE
                 SET issuer = excluded.issuer, client_id = excluded.client_id",
                args![tenant, sign_in.issuer, sign_in.client_id],
            )?,
            None => self.execute(
                "DELETE FROM tenant_sign_in WHERE tenant_id = $1",
                args![tenant],
            )?,
        };
        Ok(())
    }

    fn sign_in(&self, tenant: &TenantId) -> Result<Option<SignIn>> {
        self.query_opt(
            "SELECT issuer, client_id FROM tenant_sign_in WHERE tenant_id = $1",
            args![tenant.as_bytes().as_slice()],
        )?
        .map(|row| {
            Ok(SignIn {
                issuer: row.text(0)?,
                client_id: row.opt_text(1)?.unwrap_or_else(|| default_audience(tenant)),
            })
        })
        .transpose()
    }
}
