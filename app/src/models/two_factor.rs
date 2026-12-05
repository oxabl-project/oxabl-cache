use laravel::model::{create, model};
use laravel::time::Timestamp;

use super::User;

/// One recovery code of an account's two-factor sign-in, stored as the SHA-256 of the code. A
/// code works once: `used_at` is set when it is.
#[model(table = "two_factor_recovery_codes")]
pub struct RecoveryCode {
    pub id: i64,
    pub user_id: i64,
    #[serde(skip)]
    pub code_hash: String,
    pub used_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

/// One change to how an account signs in, by the account itself or by the deployer. Rows are
/// never changed or deleted by the app, and hold no secret and no code.
#[model(table = "account_audit")]
pub struct AccountAuditEntry {
    pub id: i64,
    pub user_id: Option<i64>,
    /// The account's email at the time.
    pub account: String,
    /// `account` for the account itself, `console` for a deployer's command.
    pub actor: String,
    pub action: String,
    pub reason: Option<String>,
    pub created_at: Timestamp,
}

/// What the account audit records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountAction {
    TwoFactorEnabled,
    TwoFactorDisabled,
    RecoveryCodesMade,
    RecoveryCodeUsed,
    TwoFactorReset,
}

impl AccountAction {
    pub const fn name(self) -> &'static str {
        match self {
            Self::TwoFactorEnabled => "two_factor.enabled",
            Self::TwoFactorDisabled => "two_factor.disabled",
            Self::RecoveryCodesMade => "two_factor.recovery_codes_made",
            Self::RecoveryCodeUsed => "two_factor.recovery_code_used",
            Self::TwoFactorReset => "two_factor.reset",
        }
    }
}

impl AccountAuditEntry {
    /// Writes one row. Inside a transaction it commits or rolls back with the change.
    pub async fn record(user: &User, actor: &str, action: AccountAction, reason: Option<&str>) -> laravel::Result<()> {
        create!(AccountAuditEntry {
            user_id: Some(user.id),
            account: user.email.as_str(),
            actor: actor,
            action: action.name(),
            reason: reason.map(str::to_owned),
            created_at: laravel::now(),
        })
        .await?;

        Ok(())
    }
}
