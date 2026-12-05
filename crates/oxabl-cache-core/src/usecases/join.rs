//! Join requests: a signed-in person's device asks to be added to a cache's roster,
//! and an owner's client decides.

use crate::domain::event::{EventData, EventKind};
use crate::domain::join::{JoinRequest, JoinState};
use crate::domain::oidc::Flow;
use crate::domain::principal::Caller;
use crate::domain::scope::Scope;
use crate::encoding::hex_encode;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::{CacheId, JoinRequestId};
use crate::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::events::{fan_out, raise};
use crate::usecases::scoped_cache::scoped_cache;

/// The domain separator of the join nonce.
pub const JOIN_NONCE_DOMAIN: &[u8] = b"oxabl-cache v1 join";
/// Pending requests one cache holds at most.
pub const MAX_PENDING_JOINS: u64 = 256;
/// Requests one read returns at most.
pub const JOIN_PAGE: usize = 256;
/// Seconds a pending request stays visible.
pub const JOIN_KEEP_SECS: i64 = 14 * 24 * 60 * 60;
const MAX_DESCRIPTOR_BYTES: usize = 256;
const DESCRIPTOR_PREFIX: &str = "oxabl-cache-member-";

/// The `nonce` a sign-in carries to bind `descriptor` to it for `cache`: the hex
/// BLAKE3 hash of the domain, the cache id's 16 bytes and the descriptor text.
pub fn join_nonce(cache: &CacheId, descriptor: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(JOIN_NONCE_DOMAIN);
    hasher.update(cache.as_bytes());
    hasher.update(descriptor.as_bytes());
    hex_encode(hasher.finalize().as_bytes())
}

fn check_descriptor(descriptor: &str) -> Result<()> {
    let shaped = descriptor.starts_with(DESCRIPTOR_PREFIX)
        && descriptor.len() <= MAX_DESCRIPTOR_BYTES
        && descriptor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if shaped {
        Ok(())
    } else {
        Err(Error::bad_request("not a member descriptor"))
    }
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Files a request to add the caller's device to the cache's roster. The caller
    /// is a signed-in user who reads the cache, and `id_token` is a fresh ID token of
    /// that same person whose `nonce` is [`join_nonce`] of the descriptor, carrying its
    /// issuer's required claim. A token of the sign-in issuer must be for the tenant's
    /// loopback client id: its own, else the sign-in's. A new request
    /// replaces the caller's pending one for the cache.
    pub async fn file_join_request<V: IdentityVerifier>(
        &self,
        verifier: &V,
        caller: &Caller,
        cache: CacheId,
        descriptor: String,
        id_token: String,
    ) -> Result<JoinRequestId> {
        check_descriptor(&descriptor)?;
        let (tenant, principal) = (caller.tenant, caller.principal);
        let reader = caller.clone();
        let (user, issuers, sign_in) = self
            .meta
            .read(move |tx| {
                scoped_cache(tx, &reader, &cache, Scope::Read)?;
                let user = tx
                    .user(&principal)?
                    .filter(|user| user.tenant == tenant && user.disabled_at.is_none())
                    .ok_or(Error::Forbidden(
                        "only a signed-in person files a join request",
                    ))?;
                Ok((user, tx.issuers_of(&tenant)?, tx.sign_in(&tenant)?))
            })
            .await?;
        let identity = verifier.verify(&issuers, &id_token).await?;
        let issuer = issuers
            .iter()
            .find(|issuer| issuer.url == identity.issuer)
            .ok_or(Error::Unauthenticated)?;
        if !self.carries_required_claim(issuer, &identity)? {
            return Err(Error::Forbidden(
                "the ID token does not carry the issuer's required claim",
            ));
        }
        if identity.issuer != user.issuer || identity.subject != user.subject {
            return Err(Error::Forbidden("the ID token names another person"));
        }
        let loopback = sign_in
            .as_ref()
            .filter(|sign_in| sign_in.issuer == identity.issuer)
            .map(|sign_in| sign_in.client_id_of(Flow::Loopback));
        if loopback.is_some_and(|client_id| identity.audience != client_id) {
            return Err(Error::bad_request(
                "the ID token is not for the tenant's loopback client",
            ));
        }
        let expected = join_nonce(&cache, &descriptor);
        let bound = identity
            .claims
            .iter()
            .any(|(name, value)| name == "nonce" && *value == expected);
        if !bound {
            return Err(Error::bad_request(
                "the ID token's nonce does not bind this descriptor",
            ));
        }
        let now = self.now();
        let request = JoinRequest {
            id: JoinRequestId::random(),
            tenant,
            cache,
            principal,
            label: user.label,
            descriptor,
            id_token,
            created_at: now,
            state: JoinState::Pending,
            decided_at: None,
        };
        let id = request.id;
        let label = request.label.clone();
        let events = self.config.events;
        self.meta
            .transact_in(TxScope::Tenant(tenant), move |tx| {
                tx.withdraw_join_requests(&cache, &principal)?;
                if tx.pending_join_requests(&cache, now - JOIN_KEEP_SECS)? >= MAX_PENDING_JOINS {
                    return Err(Error::bad_request(
                        "the cache has too many pending join requests",
                    ));
                }
                if !tx.insert_join_request(&request)? {
                    return Err(Error::internal("a new join request id collided"));
                }
                let data = EventData::new()
                    .text("tenant", &tenant.to_string())
                    .text("cache", &cache.to_string())
                    .text("request", &id.to_string())
                    .text("principal", &principal.to_string());
                let dedup = format!("{}:{id}", EventKind::JoinRequestCreated.name());
                let hook_data = EventData::new()
                    .text("cache", &cache.to_string())
                    .text("request", &id.to_string())
                    .text("label", &label);
                fan_out(
                    tx,
                    EventKind::JoinRequestCreated,
                    tenant,
                    &cache,
                    hook_data,
                    &dedup,
                    now,
                )?;
                raise(
                    tx,
                    events,
                    EventKind::JoinRequestCreated,
                    tenant,
                    data,
                    Some(dedup),
                    now,
                )?;
                Ok(())
            })
            .await?;
        Ok(id)
    }

    /// The cache's requests in `state` from the last 14 days, oldest first. Needs
    /// `cache:admin`.
    pub async fn list_join_requests(
        &self,
        caller: &Caller,
        cache: CacheId,
        state: JoinState,
    ) -> Result<Vec<JoinRequest>> {
        let caller = caller.clone();
        let since = self.now() - JOIN_KEEP_SECS;
        self.meta
            .read(move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                tx.join_requests_of(&cache, state, since, JOIN_PAGE)
            })
            .await
    }

    /// Records an owner's decision on a pending request. `Conflict` when it is
    /// already decided. Needs `cache:admin`.
    pub async fn decide_join_request(
        &self,
        caller: &Caller,
        cache: CacheId,
        id: JoinRequestId,
        state: JoinState,
    ) -> Result<()> {
        if state == JoinState::Pending {
            return Err(Error::bad_request("a decision is approved or rejected"));
        }
        let (caller, now) = (caller.clone(), self.now());
        self.meta
            .transact_in(TxScope::Tenant(caller.tenant), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                tx.join_request(&cache, &id)?.ok_or(Error::NotFound)?;
                if tx.decide_join_request(&cache, &id, state, now)? {
                    Ok(())
                } else {
                    Err(Error::Conflict(crate::error::Conflict::Exists))
                }
            })
            .await
    }
}
