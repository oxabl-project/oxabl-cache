//! The outbox side of webhook deliveries: the due ones, what became of each, and the
//! disabling of a webhook that keeps failing. Every change is fenced by the leader epoch.

use crate::domain::event::{PendingEvent, UNDELIVERED_KEEP_SECS};
use crate::domain::webhook::{
    DueWebhook, WEBHOOK_DISABLE_SECS, WEBHOOK_ROUND, WEBHOOK_ROUND_PER_HOOK, WebhookFailure,
};
use crate::engine::Engine;
use crate::error::Result;
use crate::ids::{EventId, WebhookId};
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};
use crate::usecases::event_outbox::retry_delay;

/// The `last_status` of a webhook whose last attempt delivered.
pub const DELIVERED: &str = "delivered";

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Enabled webhooks with due deliveries, each with its oldest ones. Only the leader.
    pub async fn due_webhooks(&self) -> Result<Vec<DueWebhook>> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            tx.due_webhooks(now, WEBHOOK_ROUND_PER_HOOK, WEBHOOK_ROUND)
        })
        .await
    }

    /// Records that the webhook's receiver took the delivery.
    pub async fn webhook_delivered(&self, webhook: WebhookId, delivery: EventId) -> Result<()> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            tx.mark_events_delivered(&[delivery], now)?;
            if let Some(hook) = tx.webhook(&webhook)? {
                let mut state = hook.state;
                state.last_attempt_at = Some(now);
                state.last_status = Some(DELIVERED.to_owned());
                state.failures = 0;
                state.failing_since = None;
                state.retry_at = None;
                tx.set_webhook_state(&webhook, &state)?;
            }
            Ok(())
        })
        .await
    }

    /// Records a failed delivery and why (`reason`): it is due again after a backoff, or
    /// dropped once older than [`UNDELIVERED_KEEP_SECS`]. The webhook waits as long before
    /// its next attempt, and is disabled, its deliveries dropped, once it has failed with no
    /// delivery for [`WEBHOOK_DISABLE_SECS`].
    pub async fn webhook_failed(
        &self,
        webhook: WebhookId,
        delivery: PendingEvent,
        reason: String,
    ) -> Result<WebhookFailure> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            let mut outcome = WebhookFailure::default();
            let attempts = delivery.attempts.saturating_add(1);
            if delivery.event.created_at <= now - UNDELIVERED_KEEP_SECS {
                outcome.dropped = tx.drop_event(&delivery.event.id)?;
            } else {
                tx.defer_event(&delivery.event.id, attempts, now + retry_delay(attempts))?;
            }
            let Some(hook) = tx.webhook(&webhook)? else {
                return Ok(outcome);
            };
            let mut state = hook.state;
            state.last_attempt_at = Some(now);
            state.last_status = Some(reason);
            state.failures = state.failures.saturating_add(1);
            state.retry_at = Some(now + retry_delay(state.failures));
            let since = *state.failing_since.get_or_insert(now);
            if state.disabled_at.is_none() && since <= now - WEBHOOK_DISABLE_SECS {
                state.disabled_at = Some(now);
                tx.drop_webhook_deliveries(&webhook)?;
                outcome.disabled = true;
            }
            tx.set_webhook_state(&webhook, &state)?;
            Ok(outcome)
        })
        .await
    }

    /// The number of undelivered webhook deliveries.
    pub async fn undelivered_webhook_deliveries(&self) -> Result<u64> {
        self.meta
            .read(|tx| tx.undelivered_webhook_deliveries())
            .await
    }
}
