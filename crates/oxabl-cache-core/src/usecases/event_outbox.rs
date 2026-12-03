//! The outbox side of delivery: the due events, what became of them, and purging. Every
//! change is fenced by the leader epoch, so only the leader delivers.

use crate::domain::event::{
    DELIVERED_KEEP_SECS, EVENT_BATCH, Event, PendingEvent, RETRY_BASE_SECS, RETRY_CAP_SECS,
    UNDELIVERED_KEEP_SECS,
};
use crate::engine::Engine;
use crate::error::Result;
use crate::ids::EventId;
use crate::ports::{Clock, MetadataStore, ObjectStore, PackAssembler, TxScope};

/// Seconds to wait after the `attempts`-th failed attempt: 5 s, doubling, at most an hour.
pub(crate) fn retry_delay(attempts: u32) -> i64 {
    let doublings = attempts.saturating_sub(1).min(20);
    RETRY_BASE_SECS
        .saturating_mul(1 << doublings)
        .min(RETRY_CAP_SECS)
}

impl<M, S, A, C> Engine<M, S, A, C>
where
    M: MetadataStore,
    S: ObjectStore,
    A: PackAssembler,
    C: Clock,
{
    /// Up to one batch of undelivered events that are due, oldest first. Only the leader.
    pub async fn due_events(&self) -> Result<Vec<PendingEvent>> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            tx.due_events(now, EVENT_BATCH)
        })
        .await
    }

    /// Records that the sink took these events and returns how many were undelivered.
    pub async fn events_delivered(&self, ids: Vec<EventId>) -> Result<u64> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            tx.mark_events_delivered(&ids, now)
        })
        .await
    }

    /// Records a failed attempt of each event: it is due again after [`retry_delay`], or is
    /// dropped once it is older than [`UNDELIVERED_KEEP_SECS`]. Returns the dropped events.
    pub async fn events_failed(&self, events: Vec<PendingEvent>) -> Result<Vec<Event>> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            let mut dropped = Vec::new();
            for pending in events {
                if pending.event.created_at <= now - UNDELIVERED_KEEP_SECS {
                    if tx.drop_event(&pending.event.id)? {
                        dropped.push(pending.event);
                    }
                    continue;
                }
                let attempts = pending.attempts.saturating_add(1);
                tx.defer_event(&pending.event.id, attempts, now + retry_delay(attempts))?;
            }
            Ok(dropped)
        })
        .await
    }

    /// Purges events delivered more than [`DELIVERED_KEEP_SECS`] ago and threshold marks past
    /// their time, and returns how many events it purged. Only the leader.
    pub async fn purge_events(&self) -> Result<u64> {
        let now = self.now();
        self.gc_transact_in(TxScope::Independent, move |tx| {
            tx.purge_event_marks(now)?;
            tx.purge_delivered_events(now - DELIVERED_KEEP_SECS)
        })
        .await
    }

    /// The number of undelivered events.
    pub async fn undelivered_events(&self) -> Result<u64> {
        self.meta.read(|tx| tx.undelivered_events()).await
    }
}
