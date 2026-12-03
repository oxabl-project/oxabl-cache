//! Customer webhooks of a cache: added, listed and deleted by its administrators.

use crate::domain::event::EventKind;
use crate::domain::principal::Caller;
use crate::domain::scope::Scope;
use crate::domain::webhook::{
    MAX_WEBHOOK_URL, MAX_WEBHOOKS_PER_CACHE, WEBHOOK_KINDS, WEBHOOK_SECRET_BYTES, Webhook,
    WebhookState,
};
use crate::encoding::hex_encode;
use crate::engine::Engine;
use crate::error::{Error, Result};
use crate::ids::{CacheId, WebhookId};
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::scoped_cache::scoped_cache;

/// What a new webhook hears of and where it posts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookSpec {
    /// The URL.
    pub url: String,
    /// The kinds it hears of; `None` for every kind in [`WEBHOOK_KINDS`].
    pub events: Option<Vec<EventKind>>,
}

fn fresh_secret() -> String {
    let mut bytes = [0u8; WEBHOOK_SECRET_BYTES];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    hex_encode(&bytes)
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Adds a webhook to the cache with a fresh secret, and returns it, secret included; the
    /// secret is never returned again. `vet` is the egress guard's check of the URL, run once
    /// the caller is known to hold `cache:admin`; its refusal is a bad request. A cache holds
    /// at most [`MAX_WEBHOOKS_PER_CACHE`].
    pub async fn add_webhook(
        &self,
        caller: &Caller,
        cache: CacheId,
        spec: WebhookSpec,
        vet: impl FnOnce(&str) -> std::result::Result<(), &'static str>,
    ) -> Result<Webhook> {
        let reader = caller.clone();
        self.meta
            .read(move |tx| scoped_cache(tx, &reader, &cache, Scope::CacheAdmin).map(|_| ()))
            .await?;
        if spec.url.len() > MAX_WEBHOOK_URL {
            return Err(Error::bad_request("a webhook URL is at most 2048 bytes"));
        }
        vet(&spec.url).map_err(|reason| {
            Error::bad_request(format!("the webhook URL is refused: {reason}"))
        })?;
        let events = spec.events.unwrap_or_else(|| WEBHOOK_KINDS.to_vec());
        if events.is_empty() || events.iter().any(|kind| !WEBHOOK_KINDS.contains(kind)) {
            return Err(Error::bad_request(
                "events is a non-empty list of join_request.created, quota.warning and quota.full",
            ));
        }
        let webhook = Webhook {
            id: WebhookId::random(),
            tenant: caller.tenant,
            cache,
            url: spec.url,
            secret: fresh_secret(),
            events,
            created_by: caller.principal,
            created_at: self.now(),
            state: WebhookState::default(),
        };
        let (caller, stored) = (caller.clone(), webhook.clone());
        self.meta
            .transact_in(TxScope::TenantCache(caller.tenant, cache), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                if tx.webhooks_of(&cache)?.len() >= MAX_WEBHOOKS_PER_CACHE {
                    return Err(Error::bad_request("a cache has at most 10 webhooks"));
                }
                match tx.insert_webhook(&stored)? {
                    true => Ok(()),
                    false => Err(Error::internal("a new webhook id collided")),
                }
            })
            .await?;
        Ok(webhook)
    }

    /// The cache's webhooks, oldest first, secrets included: the caller shows none. Needs
    /// `cache:admin`.
    pub async fn list_webhooks(&self, caller: &Caller, cache: CacheId) -> Result<Vec<Webhook>> {
        let caller = caller.clone();
        self.meta
            .read(move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                tx.webhooks_of(&cache)
            })
            .await
    }

    /// Enables a webhook of the cache again, as if it had never failed, and returns it.
    /// Needs `cache:admin`.
    pub async fn enable_webhook(
        &self,
        caller: &Caller,
        cache: CacheId,
        id: WebhookId,
    ) -> Result<Webhook> {
        let caller = caller.clone();
        self.meta
            .transact_in(TxScope::TenantCache(caller.tenant, cache), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                let mut hook = tx
                    .webhook(&id)?
                    .filter(|hook| hook.cache == cache)
                    .ok_or(Error::NotFound)?;
                hook.state.failures = 0;
                hook.state.failing_since = None;
                hook.state.retry_at = None;
                hook.state.disabled_at = None;
                tx.set_webhook_state(&id, &hook.state)?;
                Ok(hook)
            })
            .await
    }

    /// Deletes a webhook of the cache and its undelivered deliveries. Needs `cache:admin`.
    pub async fn delete_webhook(
        &self,
        caller: &Caller,
        cache: CacheId,
        id: WebhookId,
    ) -> Result<()> {
        let caller = caller.clone();
        self.meta
            .transact_in(TxScope::TenantCache(caller.tenant, cache), move |tx| {
                scoped_cache(tx, &caller, &cache, Scope::CacheAdmin)?;
                match tx.delete_webhook(&cache, &id)? {
                    true => Ok(()),
                    false => Err(Error::NotFound),
                }
            })
            .await
    }
}
