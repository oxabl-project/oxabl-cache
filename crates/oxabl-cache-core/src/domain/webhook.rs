//! Customer webhooks: a cache administrator's HTTPS URL that hears of the cache's events,
//! each request signed with the webhook's own secret.

use crate::domain::event::{EventKind, PendingEvent};
use crate::ids::{CacheId, PrincipalId, TenantId, WebhookId};

/// Webhooks one cache holds at most.
pub const MAX_WEBHOOKS_PER_CACHE: usize = 10;
/// The longest webhook URL, in bytes.
pub const MAX_WEBHOOK_URL: usize = 2048;
/// Random bytes in a webhook's signing secret.
pub const WEBHOOK_SECRET_BYTES: usize = 32;
/// Seconds of failed attempts, with no delivery between them, after which a webhook is
/// disabled.
pub const WEBHOOK_DISABLE_SECS: i64 = 3 * 24 * 60 * 60;
/// Deliveries of one webhook taken in one round, oldest first.
pub const WEBHOOK_ROUND_PER_HOOK: usize = 10;
/// Deliveries taken in one round, over every webhook.
pub const WEBHOOK_ROUND: usize = 100;

/// The kinds a webhook may hear of: the events of one cache.
pub const WEBHOOK_KINDS: [EventKind; 3] = [
    EventKind::JoinRequestCreated,
    EventKind::QuotaWarning,
    EventKind::QuotaFull,
];

/// One webhook as stored, its secret included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Webhook {
    /// The webhook id.
    pub id: WebhookId,
    /// The tenant of the cache.
    pub tenant: TenantId,
    /// The cache it hears of.
    pub cache: CacheId,
    /// The `https` URL requests go to; it was vetted by the egress guard when added.
    pub url: String,
    /// The key of the requests' HMAC, as text; shown once, when the webhook is added.
    pub secret: String,
    /// The kinds it hears of, a subset of [`WEBHOOK_KINDS`].
    pub events: Vec<EventKind>,
    /// Who added it.
    pub created_by: PrincipalId,
    /// When it was added, unix seconds.
    pub created_at: i64,
    /// How its deliveries have gone.
    pub state: WebhookState,
}

/// How a webhook's deliveries have gone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebhookState {
    /// When a delivery was last attempted, unix seconds.
    pub last_attempt_at: Option<i64>,
    /// `delivered`, or why the last attempt failed.
    pub last_status: Option<String>,
    /// Failed attempts since the last delivery.
    pub failures: u32,
    /// When the current run of failures began, unix seconds.
    pub failing_since: Option<i64>,
    /// After a failure, when its deliveries are tried again, unix seconds.
    pub retry_at: Option<i64>,
    /// When it was disabled for failing [`WEBHOOK_DISABLE_SECS`]; a disabled webhook hears
    /// of nothing.
    pub disabled_at: Option<i64>,
}

impl Webhook {
    /// The URL's host, the only part of the URL a listing shows.
    pub fn host(&self) -> &str {
        let rest = self.url.split_once("://").map_or("", |(_, rest)| rest);
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        &rest[..end]
    }

    /// Whether it hears of `kind` now.
    pub fn hears(&self, kind: EventKind) -> bool {
        self.state.disabled_at.is_none() && self.events.contains(&kind)
    }
}

/// The kinds of a comma-separated list of names, in [`WEBHOOK_KINDS`] order; `None` for a
/// name that is not a webhook kind.
pub fn parse_kinds(text: &str) -> Option<Vec<EventKind>> {
    let names: Vec<&str> = text.split(',').filter(|name| !name.is_empty()).collect();
    let mut kinds = Vec::new();
    for name in &names {
        let kind = EventKind::parse(name).filter(|kind| WEBHOOK_KINDS.contains(kind))?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds.sort_by_key(|kind| WEBHOOK_KINDS.iter().position(|known| known == kind));
    Some(kinds)
}

/// The stored form of `kinds`: their names, comma-separated.
pub fn kinds_text(kinds: &[EventKind]) -> String {
    kinds
        .iter()
        .map(|kind| kind.name())
        .collect::<Vec<_>>()
        .join(",")
}

/// A webhook's due deliveries, oldest first, with what posting them needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueWebhook {
    /// The webhook id.
    pub id: WebhookId,
    /// The cache it hears of.
    pub cache: CacheId,
    /// Where they go.
    pub url: String,
    /// The key of their HMAC.
    pub secret: String,
    /// The deliveries: each one event, signed and posted alone.
    pub deliveries: Vec<PendingEvent>,
}

/// What became of a failed delivery.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebhookFailure {
    /// The delivery was older than the outbox keeps undelivered events, and is gone.
    pub dropped: bool,
    /// The webhook failed for [`WEBHOOK_DISABLE_SECS`] and is now disabled.
    pub disabled: bool,
}
