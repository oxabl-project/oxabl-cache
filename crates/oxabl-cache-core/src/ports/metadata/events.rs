//! The outbox of the event sink and the marks that keep threshold events from repeating.

use crate::domain::event::{Event, ExpiringToken, PendingEvent};
use crate::error::Result;
use crate::ids::{EventId, TenantId};

/// Outbox rows and threshold marks. An event is inserted in the transaction of the change
/// that raises it, so a change that rolls back raises nothing. Outbox rows and marks depend
/// on no other row: any transaction scope may write them.
pub trait EventsTx {
    /// Adds an undelivered event, due at once; `false` when an event with its dedup key exists.
    fn insert_event(&mut self, event: &Event) -> Result<bool>;
    /// Up to `limit` undelivered events due at or before `now`, oldest first.
    fn due_events(&self, now: i64, limit: usize) -> Result<Vec<PendingEvent>>;
    /// Marks undelivered events delivered at `now` and returns how many it marked.
    fn mark_events_delivered(&mut self, ids: &[EventId], now: i64) -> Result<u64>;
    /// Records a failed attempt of an undelivered event: the attempts so far and when it
    /// is next due. `false` when it is not undelivered.
    fn defer_event(&mut self, id: &EventId, attempts: u32, next_attempt_at: i64) -> Result<bool>;
    /// Deletes an undelivered event; `false` when it is not undelivered.
    fn drop_event(&mut self, id: &EventId) -> Result<bool>;
    /// Deletes events delivered before `before` and returns how many.
    fn purge_delivered_events(&mut self, before: i64) -> Result<u64>;
    /// The number of undelivered events.
    fn undelivered_events(&self) -> Result<u64>;
    /// The level of the mark of `subject`, when it has one.
    fn event_mark(&self, subject: &str) -> Result<Option<u32>>;
    /// Sets the mark of `subject`, a subject of `tenant`, until `until`.
    fn set_event_mark(
        &mut self,
        subject: &str,
        tenant: &TenantId,
        level: u32,
        until: i64,
    ) -> Result<()>;
    /// Removes the mark of `subject`; `false` when it had none.
    fn clear_event_mark(&mut self, subject: &str) -> Result<bool>;
    /// Removes marks kept until before `before` and returns how many.
    fn purge_event_marks(&mut self, before: i64) -> Result<u64>;
    /// Unrevoked tokens that expire after `now` and at or before `until`, at most `limit`,
    /// the soonest first.
    fn expiring_tokens(&self, now: i64, until: i64, limit: usize) -> Result<Vec<ExpiringToken>>;
}
