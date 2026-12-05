use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One action of the operator console: who, on which tenant, what it was before and after, and
/// why. The deployer's commands that grant and revoke the operator role write here too, without a
/// tenant. Rows are never changed or deleted by the app.
#[model(table = "console_audit")]
pub struct ConsoleAuditEntry {
    pub id: i64,
    /// The operator's account in the hosted service; `None` self-hosted and for a command.
    pub actor_id: Option<i64>,
    /// The operator as a person reads it: an account's email, a member's principal on the cache
    /// server, `console` for a deployer's command, or `billing` when billing ended an override.
    pub actor: String,
    pub action: String,
    pub tenant_id: Option<String>,
    /// The public id of the organization that owns the tenant, in the hosted service.
    pub organization: Option<String>,
    pub before: Value,
    pub after: Value,
    pub reason: String,
    pub created_at: Timestamp,
}

/// What the console audit records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleAction {
    Suspended,
    Resumed,
    QuotaSet,
    OverrideCleared,
    /// Billing's state changed after an override, so billing took the tenant back.
    OverrideEnded,
    OperatorGranted,
    OperatorRevoked,
}

impl ConsoleAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Suspended => "tenant.suspended",
            Self::Resumed => "tenant.resumed",
            Self::QuotaSet => "tenant.quota_set",
            Self::OverrideCleared => "override.cleared",
            Self::OverrideEnded => "override.ended",
            Self::OperatorGranted => "operator.granted",
            Self::OperatorRevoked => "operator.revoked",
        }
    }
}

/// Who acts on the console, as the audit names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    pub id: Option<i64>,
    pub name: String,
}

impl Actor {
    /// The deployer, through a console command.
    pub fn command() -> Self {
        Self {
            id: None,
            name: "console".to_owned(),
        }
    }

    /// Billing, which ends an override when its own state changes.
    pub fn billing() -> Self {
        Self {
            id: None,
            name: "billing".to_owned(),
        }
    }
}

/// One console audit row, before it is written.
pub struct ConsoleRecord<'a> {
    pub actor: &'a Actor,
    pub action: ConsoleAction,
    pub tenant: Option<&'a str>,
    pub organization: Option<&'a str>,
    pub before: Value,
    pub after: Value,
    pub reason: &'a str,
}

impl ConsoleAuditEntry {
    /// Writes one row. Inside a transaction it commits or rolls back with the action.
    pub async fn record(record: ConsoleRecord<'_>) -> laravel::Result<()> {
        create!(ConsoleAuditEntry {
            actor_id: record.actor.id,
            actor: record.actor.name.as_str(),
            action: record.action.name(),
            tenant_id: record.tenant.map(str::to_owned),
            organization: record.organization.map(str::to_owned),
            before: record.before,
            after: record.after,
            reason: record.reason,
            created_at: laravel::now(),
        })
        .await?;

        Ok(())
    }
}

/// What an operator's override holds against billing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum OverrideKind {
    /// The tenant's status: billing neither suspends nor resumes it.
    Status,
    /// The tenant's limits: billing does not set them.
    Limits,
}

impl OverrideKind {
    pub const ALL: [Self; 2] = [Self::Status, Self::Limits];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Limits => "limits",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// An operator's word over billing on an organization's tenant, until an operator clears it or
/// billing's own state moves on from `basis` (see `crate::hosted::billing::overrides`).
#[model(table = "billing_overrides")]
pub struct BillingOverride {
    pub id: i64,
    pub organization_id: i64,
    pub kind: OverrideKind,
    /// What the operator set: `active` or `suspended` for the status, the limits as JSON.
    pub value: String,
    /// Billing's state when the operator overrode it; `None` when no change of billing's state
    /// ends the override (an operator's suspension).
    pub basis: Option<String>,
    pub actor_id: Option<i64>,
    pub actor: String,
    pub reason: String,
    pub created_at: Timestamp,
}
