use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use super::Role;

/// One event of the cache server's event sink, kept once by its id. `organization_id` is the
/// organization whose tenant the event names, or `None` when no organization owns that tenant.
#[model]
pub struct CacheEvent {
    pub id: i64,
    /// `e_` and 26 base32 characters: the id the server keeps across redeliveries.
    pub event_id: String,
    /// The server's name for it, such as `join_request.created`.
    pub kind: String,
    pub tenant_id: String,
    pub organization_id: Option<i64>,
    /// The event's `data` object, as JSON text: ids and numbers, never a secret.
    pub data: String,
    pub occurred_at: Timestamp,
    pub received_at: Timestamp,
}

/// A person's choice for one kind of notice in one organization. Without a row the kind is on.
#[model]
pub struct NoticePreference {
    pub id: i64,
    pub user_id: i64,
    pub organization_id: i64,
    pub kind: NoticeKind,
    pub enabled: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One notice mailed: one event to one person. The unique pair keeps a redelivered event, or a
/// retried job, from mailing anyone twice.
#[model]
pub struct Notice {
    pub id: i64,
    pub cache_event_id: i64,
    pub user_id: i64,
    pub created_at: Timestamp,
}

/// What a notice is about. Each kind but `PaymentFailed` comes from one event of the server;
/// payment failures come with billing, and the kind exists now so its preference does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    JoinRequest,
    TokenExpiring,
    QuotaWarning,
    QuotaFull,
    TenantSuspended,
    AdminBound,
    PaymentFailed,
}

impl NoticeKind {
    pub const ALL: [Self; 7] = [
        Self::JoinRequest,
        Self::TokenExpiring,
        Self::QuotaWarning,
        Self::QuotaFull,
        Self::TenantSuspended,
        Self::AdminBound,
        Self::PaymentFailed,
    ];

    /// The kind of a server event's name. An event of another name raises no notice.
    pub fn of_event(name: &str) -> Option<Self> {
        match name {
            "join_request.created" => Some(Self::JoinRequest),
            "token.expiring" => Some(Self::TokenExpiring),
            "quota.warning" => Some(Self::QuotaWarning),
            "quota.full" => Some(Self::QuotaFull),
            "tenant.suspended" => Some(Self::TenantSuspended),
            "admin.bound" => Some(Self::AdminBound),
            _ => None,
        }
    }

    /// The roles of an organization that receive this kind.
    pub const fn roles(self) -> &'static [Role] {
        match self {
            Self::JoinRequest | Self::TokenExpiring => &[Role::Owner, Role::Admin],
            Self::QuotaWarning | Self::QuotaFull => &[Role::Owner, Role::Admin, Role::Billing],
            Self::TenantSuspended | Self::PaymentFailed => &[Role::Owner, Role::Billing],
            Self::AdminBound => &[Role::Owner],
        }
    }

    pub fn reaches(self, role: Role) -> bool {
        self.roles().contains(&role)
    }

    /// Whether someone in `role` may turn this kind off. An owner always hears of a suspension.
    pub fn can_turn_off(self, role: Role) -> bool {
        !(self == Self::TenantSuspended && role == Role::Owner)
    }

    /// Whether the app mails this kind yet. Payment failures wait for billing.
    pub const fn is_sent(self) -> bool {
        !matches!(self, Self::PaymentFailed)
    }
}
