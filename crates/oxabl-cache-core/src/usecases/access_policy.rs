//! Access policies: who may sign in, and what they get, decided by a claim of the IdP.

use crate::domain::oidc::{AccessPolicy, ClaimCondition};
use crate::domain::principal::Caller;
use crate::domain::scope::{Grant, Scope, ScopeSet};
use crate::engine::Engine;
use crate::error::{Conflict, Error, Result};
use crate::ids::{CacheId, TenantId};
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::oidc_rules::check_claim_name;
use std::collections::BTreeMap;

const MAX_NAME_BYTES: usize = 128;
const MAX_VALUE_BYTES: usize = 512;
/// Most access policies one tenant may hold; every human sign-in checks them all.
pub const MAX_ACCESS_POLICIES: usize = 64;

/// An access policy to create.
#[derive(Debug, Clone)]
pub struct AccessPolicySpec {
    /// The tenant's name for the policy; the natural key.
    pub name: String,
    /// The registered issuer URL tokens must come from.
    pub issuer: String,
    /// The claim to match, such as `groups`.
    pub claim: String,
    /// The value the claim must hold or, for an array claim, contain.
    pub value: String,
    /// What a matching user may do, per cache.
    pub grants: Vec<Grant>,
}

/// What the dashboard needs to start a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInConfig {
    /// The tenant.
    pub tenant: TenantId,
    /// The issuer people sign in with.
    pub issuer: String,
    /// The client id at the issuer; the audience every exchange requires.
    pub client_id: String,
}

fn human_scopes() -> ScopeSet {
    [Scope::Read, Scope::WritePersonal].into_iter().collect()
}

fn checked_grants(grants: Vec<Grant>) -> Result<Vec<Grant>> {
    let mut merged: BTreeMap<[u8; CacheId::LEN], (CacheId, ScopeSet)> = BTreeMap::new();
    for grant in grants {
        let Some(cache) = grant.cache else {
            return Err(Error::bad_request("an access grant names a cache"));
        };
        if grant.scopes.is_empty() {
            return Err(Error::bad_request("a grant names at least one scope"));
        }
        if grant.scopes.bits() & !human_scopes().bits() != 0 {
            return Err(Error::bad_request(
                "an access policy grants read and write:personal only",
            ));
        }
        let entry = merged
            .entry(*cache.as_bytes())
            .or_insert((cache, ScopeSet::EMPTY));
        entry.1 = ScopeSet::from_bits(entry.1.bits() | grant.scopes.bits())
            .ok_or_else(|| Error::internal("scope union"))?;
    }
    if merged.is_empty() {
        return Err(Error::bad_request("a policy grants at least one cache"));
    }
    Ok(merged
        .into_values()
        .map(|(cache, scopes)| Grant {
            cache: Some(cache),
            scopes,
        })
        .collect())
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(Error::bad_request(
            "a policy name is 1 to 128 printable characters",
        ));
    }
    Ok(())
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Creates an access policy and returns whether it is new. The identical policy
    /// again is not new; a different one of the same name is a conflict. Grants
    /// `read` and `write:personal` only. Needs `tenant:admin`.
    pub async fn create_access_policy(
        &self,
        caller: &Caller,
        spec: AccessPolicySpec,
    ) -> Result<bool> {
        caller.require_tenant_admin()?;
        let key = self
            .config
            .claim_key
            .clone()
            .ok_or(Error::NotConfigured("the claim hash key"))?;
        check_name(&spec.name)?;
        check_claim_name(&spec.claim)?;
        if spec.value.is_empty() || spec.value.len() > MAX_VALUE_BYTES {
            return Err(Error::bad_request("a claim value is 1 to 512 bytes"));
        }
        let grants = checked_grants(spec.grants)?;
        let tenant = caller.tenant;
        let policy = AccessPolicy {
            tenant,
            condition: ClaimCondition {
                value_hash: key.hash(&tenant, &spec.issuer, &spec.claim, &spec.value),
                claim: spec.claim,
            },
            name: spec.name,
            issuer: spec.issuer,
            grants,
            created_at: self.now(),
        };
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                tx.issuer(&tenant, &policy.issuer)?.ok_or_else(|| {
                    Error::bad_request("the issuer is not registered for this tenant")
                })?;
                for grant in &policy.grants {
                    if let Some(cache) = &grant.cache {
                        tx.cache(&tenant, cache)?.ok_or(Error::NotFound)?;
                    }
                }
                if let Some(existing) = tx.access_policy_named(&tenant, &policy.name)? {
                    let same = existing.issuer == policy.issuer
                        && existing.condition == policy.condition
                        && existing.grants == policy.grants;
                    return if same {
                        Ok(false)
                    } else {
                        Err(Error::Conflict(Conflict::Exists))
                    };
                }
                if tx.access_policies_of(&tenant)?.len() >= MAX_ACCESS_POLICIES {
                    return Err(Error::bad_request(
                        "a tenant holds at most 64 access policies",
                    ));
                }
                if tx.insert_access_policy(&policy)? {
                    Ok(true)
                } else {
                    Err(Error::Conflict(Conflict::Exists))
                }
            })
            .await
    }

    /// The tenant's access policies; claim values are never stored, so none are
    /// returned. Needs `tenant:admin`.
    pub async fn list_access_policies(&self, caller: &Caller) -> Result<Vec<AccessPolicy>> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        self.meta
            .read(move |tx| tx.access_policies_of(&tenant))
            .await
    }

    /// Deletes an access policy. Sessions it already granted run to their end (at
    /// most an hour); the next sign-in no longer gets its grants. Needs `tenant:admin`.
    pub async fn remove_access_policy(&self, caller: &Caller, name: String) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                if tx.delete_access_policy(&tenant, &name)? {
                    Ok(())
                } else {
                    Err(Error::NotFound)
                }
            })
            .await
    }

    /// Sets, or with `None` clears, the issuer people sign in with. It must be
    /// registered for the tenant. Needs `tenant:admin`.
    pub async fn set_sign_in_issuer(&self, caller: &Caller, issuer: Option<String>) -> Result<()> {
        caller.require_tenant_admin()?;
        let tenant = caller.tenant;
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                if let Some(issuer) = &issuer {
                    tx.issuer(&tenant, issuer)?.ok_or_else(|| {
                        Error::bad_request("the issuer is not registered for this tenant")
                    })?;
                }
                tx.set_sign_in_issuer(&tenant, issuer.as_deref())
            })
            .await
    }

    /// The sign-in settings of an active tenant, for anyone; `NotFound` when the
    /// tenant is unknown, suspended or has no sign-in issuer, alike.
    pub async fn sign_in_config(&self, tenant: TenantId) -> Result<SignInConfig> {
        let issuer = self
            .meta
            .read(move |tx| {
                let active = tx.tenant(&tenant)?.is_some_and(|found| {
                    found.status == crate::domain::tenant::TenantStatus::Active
                });
                if active {
                    tx.sign_in_issuer(&tenant)
                } else {
                    Ok(None)
                }
            })
            .await?
            .ok_or(Error::NotFound)?;
        Ok(SignInConfig {
            tenant,
            issuer,
            client_id: format!("oxabl-cache:{tenant}"),
        })
    }
}
