//! Customer webhooks of caches and their rows in the event outbox.

use crate::domain::event::Event;
use crate::domain::webhook::{DueWebhook, Webhook, WebhookState};
use crate::error::Result;
use crate::ids::{CacheId, WebhookId};

/// Webhooks and their deliveries. A delivery is an outbox row of one webhook: the outbox's
/// retry, drop and purge apply to it, while [`EventsTx`](super::EventsTx) reads only the
/// operator sink's rows. Deleting a webhook deletes its deliveries.
pub trait WebhooksTx {
    /// Inserts a webhook; `false` if the id exists.
    fn insert_webhook(&mut self, webhook: &Webhook) -> Result<bool>;
    /// The cache's webhooks, oldest first.
    fn webhooks_of(&self, cache: &CacheId) -> Result<Vec<Webhook>>;
    /// The webhook with this id, of any cache.
    fn webhook(&self, id: &WebhookId) -> Result<Option<Webhook>>;
    /// Whether any webhook exists.
    fn any_webhook(&self) -> Result<bool>;
    /// Deletes the cache's webhook and its deliveries; `false` if the cache has no such
    /// webhook.
    fn delete_webhook(&mut self, cache: &CacheId, id: &WebhookId) -> Result<bool>;
    /// Records how the webhook's deliveries have gone; `false` if it is gone.
    fn set_webhook_state(&mut self, id: &WebhookId, state: &WebhookState) -> Result<bool>;
    /// Deletes the webhook's undelivered deliveries and returns how many.
    fn drop_webhook_deliveries(&mut self, id: &WebhookId) -> Result<u64>;
    /// Adds an undelivered delivery of `event` to `webhook`, due at once; `false` when an
    /// outbox row with its dedup key exists.
    fn insert_webhook_delivery(&mut self, event: &Event, webhook: &WebhookId) -> Result<bool>;
    /// Enabled webhooks with deliveries due at or before `now`: at most `per_hook` of each,
    /// at most `limit` in all, the webhook with the oldest due delivery first.
    fn due_webhooks(&self, now: i64, per_hook: usize, limit: usize) -> Result<Vec<DueWebhook>>;
    /// The number of undelivered deliveries of every webhook.
    fn undelivered_webhook_deliveries(&self) -> Result<u64>;
}
