use laravel::model::model;
use laravel::time::Timestamp;

/// One Stripe event, kept once by its id so a redelivery does nothing. Its payload is not kept:
/// it may hold a customer's name, email or address, and the organization keeps what it needs.
#[model(table = "stripe_events")]
pub struct StripeEventRecord {
    pub id: i64,
    /// `evt_…`.
    pub event_id: String,
    /// Stripe's event type, such as `invoice.paid`.
    pub kind: String,
    /// The organization the event changed, when it found one.
    pub organization_id: Option<i64>,
    /// The event's `created`.
    pub occurred_at: Timestamp,
    pub received_at: Timestamp,
}
