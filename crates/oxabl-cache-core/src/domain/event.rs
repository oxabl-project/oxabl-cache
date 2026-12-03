//! Events the server raises for the operator's event sink, and the outbox rows that carry
//! them until the sink has them.

use crate::ids::{CredentialId, EventId, PrincipalId, TenantId};

/// Days before a token's expiry at which `token.expiring` is raised, the earliest first.
pub const TOKEN_NOTICE_DAYS: [u32; 2] = [14, 3];
/// Usage, in thousandths of the hard quota, at which `quota.warning` is raised.
pub const QUOTA_WARNING_PERMILLE: u64 = 800;
/// Usage, in thousandths of the hard quota, at which `quota.full` is raised.
pub const QUOTA_FULL_PERMILLE: u64 = 1000;
/// Usage, in thousandths of the hard quota, below which a quota notice may be raised again.
pub const QUOTA_REARM_PERMILLE: u64 = 750;
/// Events sent in one request to the sink.
pub const EVENT_BATCH: usize = 100;
/// Seconds before the first retry of an event the sink did not take; each retry doubles it.
pub const RETRY_BASE_SECS: i64 = 5;
/// The longest wait between two attempts of one event, in seconds.
pub const RETRY_CAP_SECS: i64 = 60 * 60;
/// Seconds an undelivered event is tried before it is dropped.
pub const UNDELIVERED_KEEP_SECS: i64 = 3 * 24 * 60 * 60;
/// Seconds a delivered event is kept before it is purged.
pub const DELIVERED_KEEP_SECS: i64 = 7 * 24 * 60 * 60;

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// A person asked to join a cache.
    JoinRequestCreated,
    /// A token expires in 14 or 3 days.
    TokenExpiring,
    /// Usage reached 80% of a hard quota.
    QuotaWarning,
    /// Usage reached a hard quota.
    QuotaFull,
    /// An operator suspended the tenant.
    TenantSuspended,
    /// A principal became a tenant administrator.
    AdminBound,
}

impl EventKind {
    /// Every kind.
    pub const ALL: [Self; 6] = [
        Self::JoinRequestCreated,
        Self::TokenExpiring,
        Self::QuotaWarning,
        Self::QuotaFull,
        Self::TenantSuspended,
        Self::AdminBound,
    ];

    /// The name the sink receives.
    pub const fn name(self) -> &'static str {
        match self {
            Self::JoinRequestCreated => "join_request.created",
            Self::TokenExpiring => "token.expiring",
            Self::QuotaWarning => "quota.warning",
            Self::QuotaFull => "quota.full",
            Self::TenantSuspended => "tenant.suspended",
            Self::AdminBound => "admin.bound",
        }
    }

    /// The kind of a name.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// One event as the outbox holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The id the receiver deduplicates by.
    pub id: EventId,
    /// What happened.
    pub kind: EventKind,
    /// The tenant it happened in.
    pub tenant: TenantId,
    /// A JSON object of ids and numbers; never a token, a secret or an ID token.
    pub data: String,
    /// At most one event holds this key: a second one is not raised.
    pub dedup_key: String,
    /// When it was raised, unix seconds.
    pub created_at: i64,
}

/// An undelivered event and the attempts made so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEvent {
    /// The event.
    pub event: Event,
    /// Failed attempts so far.
    pub attempts: u32,
}

/// An unrevoked token close to its expiry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpiringToken {
    /// Public id.
    pub id: CredentialId,
    /// The tenant it belongs to.
    pub tenant: TenantId,
    /// The principal it acts as.
    pub principal: PrincipalId,
    /// Creation time, unix seconds.
    pub created_at: i64,
    /// Expiry, unix seconds.
    pub expires_at: i64,
}

/// Builds the JSON object of an event's data.
#[derive(Debug)]
pub struct EventData(String);

impl EventData {
    /// An empty object.
    pub fn new() -> Self {
        Self(String::from("{"))
    }

    fn key(&mut self, key: &str) {
        if self.0.len() > 1 {
            self.0.push(',');
        }
        push_string(&mut self.0, key);
        self.0.push(':');
    }

    /// Adds a text member.
    pub fn text(mut self, key: &str, value: &str) -> Self {
        self.key(key);
        push_string(&mut self.0, value);
        self
    }

    /// Adds a number member.
    pub fn int(mut self, key: &str, value: i64) -> Self {
        self.key(key);
        self.0.push_str(&value.to_string());
        self
    }

    /// Adds a `null` member.
    pub fn null(mut self, key: &str) -> Self {
        self.key(key);
        self.0.push_str("null");
        self
    }

    /// The object's text.
    pub fn finish(mut self) -> String {
        self.0.push('}');
        self.0
    }
}

impl Default for EventData {
    fn default() -> Self {
        Self::new()
    }
}

fn push_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}
