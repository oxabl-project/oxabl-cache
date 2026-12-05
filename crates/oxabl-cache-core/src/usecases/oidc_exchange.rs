//! Exchanging a verified identity token for a session.

use crate::domain::oidc::{AccessPolicy, Issuer, WorkloadPolicy};
use crate::domain::scope::{Grant, Scope, ScopeSet};
use crate::domain::tenant::TenantStatus;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::{CacheId, TenantId};
use crate::ports::{
    Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, VerifiedIdentity,
};
use crate::usecases::token_create::NewCredential;
use subtle::ConstantTimeEq;

/// A session opened by an identity token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchanged {
    /// The session credential, shown once.
    pub session: NewCredential,
    /// What the session may do.
    pub grants: Vec<Grant>,
}

enum Resolved {
    Workload(crate::ids::PrincipalId, Vec<Grant>),
    User(crate::ids::PrincipalId, Vec<Grant>),
    NewUser(Vec<Grant>),
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Verifies an identity token for a tenant and opens a session: a workload
    /// session when trust policies match, a user session when the token's issuer and
    /// subject name a registered user. A token for a pending flow client id first completes
    /// it, when it proves it (`complete_flow_client`). A token without its issuer's
    /// required claim, and anything else, is `Unauthenticated`; a token for a pending flow
    /// client id that completes nothing may be `Forbidden`, which callers answer alike.
    pub async fn exchange_identity<V: IdentityVerifier>(
        &self,
        verifier: &V,
        tenant: TenantId,
        id_token: &str,
    ) -> Result<Exchanged> {
        let issuers = self.exchange_issuers(tenant).await?;
        let identity = match verifier.verify(&issuers, id_token).await {
            Err(Error::Unauthenticated) => {
                if !self
                    .complete_flow_client(verifier, tenant, id_token)
                    .await?
                {
                    return Err(Error::Unauthenticated);
                }
                let issuers = self.exchange_issuers(tenant).await?;
                let identity = verifier.verify(&issuers, id_token).await?;
                return self.open_exchanged(tenant, issuers, identity).await;
            }
            other => other?,
        };
        self.open_exchanged(tenant, issuers, identity).await
    }

    /// The issuers of an active tenant; `Unauthenticated` when it has none or is unknown.
    async fn exchange_issuers(&self, tenant: TenantId) -> Result<Vec<Issuer>> {
        let (status, issuers) = self
            .meta
            .read(move |tx| {
                let status = tx.tenant(&tenant)?.map(|found| found.status);
                let issuers = tx.issuers_of(&tenant)?;
                Ok((status, issuers))
            })
            .await?;
        match status {
            None => return Err(Error::Unauthenticated),
            Some(TenantStatus::Suspended) => return Err(Error::TenantSuspended),
            Some(TenantStatus::Active) => {}
        }
        if issuers.is_empty() {
            return Err(Error::Unauthenticated);
        }
        Ok(issuers)
    }

    /// Opens the session a verified identity earns.
    async fn open_exchanged(
        &self,
        tenant: TenantId,
        issuers: Vec<Issuer>,
        identity: VerifiedIdentity,
    ) -> Result<Exchanged> {
        let issuer = issuers
            .iter()
            .find(|issuer| issuer.url == identity.issuer)
            .ok_or(Error::Unauthenticated)?;
        if !self.carries_required_claim(issuer, &identity)? {
            return Err(Error::Unauthenticated);
        }
        let key = self.config.claim_key.clone();
        let admin = self.admin_rule_matches(tenant, &identity);
        let label = identity.label().to_owned();
        let (issuer, subject) = (identity.issuer.clone(), identity.subject.clone());
        let resolved = self
            .meta
            .read(move |tx| {
                let (workloads, policies) = match &key {
                    Some(_) => (tx.policies_of(&tenant)?, tx.access_policies_of(&tenant)?),
                    None => (Vec::new(), Vec::new()),
                };
                let matched: Vec<&WorkloadPolicy> = key.as_ref().map_or_else(Vec::new, |key| {
                    workloads
                        .iter()
                        .filter(|policy| policy_matches(policy, &identity, key, &tenant))
                        .collect()
                });
                if let Some(first) = matched.first() {
                    let grants = union_grants(matched.iter().flat_map(|policy| &policy.grants));
                    return Ok(Resolved::Workload(first.id, grants));
                }
                let access: Vec<&AccessPolicy> = key.as_ref().map_or_else(Vec::new, |key| {
                    policies
                        .iter()
                        .filter(|policy| access_matches(policy, &identity, key, &tenant))
                        .collect()
                });
                let mut granted = Vec::new();
                for grant in union_grants(access.iter().flat_map(|policy| &policy.grants)) {
                    let live = match &grant.cache {
                        Some(cache) => tx.cache(&tenant, cache)?.is_some(),
                        None => false,
                    };
                    if live {
                        granted.push(grant);
                    }
                }
                if admin {
                    granted.push(Grant {
                        cache: None,
                        scopes: ScopeSet::EMPTY.with(Scope::TenantAdmin),
                    });
                }
                match tx.user_by_subject(&tenant, &identity.issuer, &identity.subject)? {
                    Some(user) if user.disabled_at.is_none() => {
                        Ok(Resolved::User(user.id, granted))
                    }
                    Some(_) => Err(Error::Unauthenticated),
                    None if !granted.is_empty() || !access.is_empty() => {
                        Ok(Resolved::NewUser(granted))
                    }
                    None => Err(Error::Unauthenticated),
                }
            })
            .await?;
        match resolved {
            Resolved::Workload(principal, grants) => {
                let session = self
                    .open_workload_session(tenant, principal, grants.clone())
                    .await?;
                Ok(Exchanged { session, grants })
            }
            Resolved::User(user, granted) => {
                let (session, grants) = self.user_session(tenant, user, granted).await?;
                Ok(Exchanged { session, grants })
            }
            Resolved::NewUser(granted) => {
                let user = self.provision_user(tenant, issuer, subject, label).await?;
                let (session, grants) = self.user_session(tenant, user, granted).await?;
                Ok(Exchanged { session, grants })
            }
        }
    }

    /// Registers a user an access policy admitted, or finds the one a concurrent
    /// sign-in registered first.
    async fn provision_user(
        &self,
        tenant: TenantId,
        issuer: String,
        subject: String,
        label: String,
    ) -> Result<crate::ids::PrincipalId> {
        let user = crate::ports::metadata::User {
            id: crate::ids::PrincipalId::random(),
            tenant,
            issuer,
            subject,
            label,
            created_at: self.now(),
            disabled_at: None,
        };
        self.meta
            .transact_in(crate::ports::TxScope::Tenant(tenant), move |tx| {
                if tx.insert_user(&user)? {
                    return Ok(user.id);
                }
                match tx.user_by_subject(&tenant, &user.issuer, &user.subject)? {
                    Some(found) if found.disabled_at.is_none() => Ok(found.id),
                    _ => Err(Error::Unauthenticated),
                }
            })
            .await
    }
}

fn policy_matches(
    policy: &WorkloadPolicy,
    identity: &VerifiedIdentity,
    key: &crate::domain::claim_key::ClaimKey,
    tenant: &TenantId,
) -> bool {
    policy.issuer == identity.issuer
        && !policy.conditions.is_empty()
        && policy.conditions.iter().all(|condition| {
            identity
                .claims
                .iter()
                .filter(|(name, _)| *name == condition.claim)
                .any(|(_, value)| {
                    let hash = key.hash(tenant, &policy.issuer, &condition.claim, value);
                    bool::from(hash.ct_eq(&condition.value_hash))
                })
        })
}

fn access_matches(
    policy: &AccessPolicy,
    identity: &VerifiedIdentity,
    key: &crate::domain::claim_key::ClaimKey,
    tenant: &TenantId,
) -> bool {
    let condition = &policy.condition;
    policy.issuer == identity.issuer
        && identity
            .claims
            .iter()
            .chain(&identity.members)
            .filter(|(name, _)| *name == condition.claim)
            .any(|(_, value)| {
                let hash = key.hash(tenant, &policy.issuer, &condition.claim, value);
                bool::from(hash.ct_eq(&condition.value_hash))
            })
}

/// The union of cache grants per cache, in the order caches first appear.
fn union_grants<'g>(grants: impl Iterator<Item = &'g Grant>) -> Vec<Grant> {
    let mut merged: Vec<(CacheId, ScopeSet)> = Vec::new();
    for grant in grants {
        let Some(cache) = grant.cache else { continue };
        match merged.iter_mut().find(|(id, _)| *id == cache) {
            Some((_, scopes)) => {
                *scopes =
                    ScopeSet::from_bits(scopes.bits() | grant.scopes.bits()).unwrap_or(*scopes);
            }
            None => merged.push((cache, grant.scopes)),
        }
    }
    merged
        .into_iter()
        .map(|(cache, scopes)| Grant {
            cache: Some(cache),
            scopes,
        })
        .collect()
}
