//! Two-factor sign-in: a TOTP app (RFC 6238) and ten recovery codes. Optional for an account and
//! required for an operator of the console. When an account has it, every sign-in (a password or
//! a provider) and every re-authentication asks for a code before it counts.
//!
//! The secret is kept encrypted with the app's key and shown only while it is set up; recovery
//! codes are kept as hashes and shown once. The last accepted time step is kept, so a code never
//! works twice. Each check counts a wrong code against the account and the address.

pub mod challenge;
pub mod settings;
pub mod totp;

use laravel::db;
use laravel::model::{create, update};
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;

use crate::models::{AccountAction, AccountAuditEntry, RecoveryCode, User};

/// The recovery codes an account gets each time.
pub const RECOVERY_CODES: usize = 10;
/// What a wrong code gets, whatever was wrong with it.
pub const WRONG_CODE: &str = "The code is wrong.";

/// Back to the page that asked for the code, with [`WRONG_CODE`] on its field. The page is named:
/// the browser reaches it through Inertia's requests, which the session does not keep as the page
/// to go back to, and the page policy sends no referrer.
pub fn wrong_code(page: &str) -> laravel::prelude::Redirect {
    laravel::prelude::Redirect::to(page).with_errors(laravel::validation::InvalidInput::new().with("code", WRONG_CODE))
}
/// Wrong codes one account may send in a minute, and in an hour, from any address.
const WRONG_CODES_PER_MINUTE: u32 = 5;
const WRONG_CODES_PER_HOUR: u32 = 20;

/// The actor of a change the account made itself, as the account audit names it.
pub const BY_ACCOUNT: &str = "account";
/// The actor of a deployer's command.
pub const BY_CONSOLE: &str = "console";

fn now_step() -> i64 {
    totp::step_at(laravel::now().timestamp().as_second())
}

fn limits(user: &User) -> [(String, Limit); 2] {
    [
        (
            format!("two-factor-minute:{}", user.id),
            Limit::per_minute(WRONG_CODES_PER_MINUTE),
        ),
        (
            format!("two-factor-hour:{}", user.id),
            Limit::per_hour(WRONG_CODES_PER_HOUR),
        ),
    ]
}

/// What may answer the check.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Accept {
    /// The app's code only: the setup, before any recovery code exists.
    AppCode,
    /// The app's code or a recovery code.
    AnyCode,
}

/// Checks a code of the app or a recovery code of an account that has two-factor sign-in on.
/// A wrong one counts against the account; too many get the `429` page.
pub async fn check(user: &User, typed: &str) -> laravel::Result<bool> {
    check_with(user, typed, Accept::AnyCode).await
}

/// Checks the app's code during the setup.
pub async fn check_setup(user: &User, typed: &str) -> laravel::Result<bool> {
    check_with(user, typed, Accept::AppCode).await
}

async fn check_with(user: &User, typed: &str, accept: Accept) -> laravel::Result<bool> {
    let limits = limits(user);
    for (key, limit) in &limits {
        rate_limit::check(key, *limit).await??;
    }
    let accepted = match totp::as_app_code(typed) {
        Some(code) => accept_app_code(user, &code).await?,
        None if accept == Accept::AnyCode => accept_recovery_code(user, typed).await?,
        None => false,
    };
    if !accepted {
        for (key, limit) in &limits {
            rate_limit::hit(key, *limit).await?;
        }
    }

    Ok(accepted)
}

/// Accepts a code of a step later than the last accepted one. The update only moves the step
/// forward, so two requests with one code cannot both pass.
async fn accept_app_code(user: &User, code: &str) -> laravel::Result<bool> {
    let Some(key) = user
        .two_factor_secret
        .as_deref()
        .and_then(|secret| totp::base32_decode(secret))
    else {
        return Ok(false);
    };
    let Some(step) = totp::matching_step(&key, code, now_step(), user.two_factor_last_step) else {
        return Ok(false);
    };
    let moved = update!(User::query()
        .filter(User::id.eq(user.id))
        .filter(User::two_factor_last_step.is_null() | User::two_factor_last_step.lt(step)) {
        two_factor_last_step: Some(step),
    })
    .await?;

    Ok(moved == 1)
}

async fn accept_recovery_code(user: &User, typed: &str) -> laravel::Result<bool> {
    if !user.has_two_factor() {
        return Ok(false);
    }
    let Some(hash) = totp::recovery_hash(typed) else {
        return Ok(false);
    };
    db::transaction(async |_| {
        let used = update!(RecoveryCode::query()
            .filter(RecoveryCode::user_id.eq(user.id))
            .filter(RecoveryCode::code_hash.eq(&hash))
            .filter(RecoveryCode::used_at.is_null()) {
            used_at: Some(laravel::now()),
        })
        .await?;
        if used != 1 {
            return Ok(false);
        }
        AccountAuditEntry::record(user, BY_ACCOUNT, AccountAction::RecoveryCodeUsed, None).await?;

        Ok(true)
    })
    .await
}

/// The recovery codes the account has not used.
pub async fn codes_left(user: &User) -> laravel::Result<u64> {
    RecoveryCode::query()
        .filter(RecoveryCode::user_id.eq(user.id))
        .filter(RecoveryCode::used_at.is_null())
        .count()
        .await
}

/// Starts the setup with a new secret, replacing one that was not confirmed.
pub async fn start(user: &User) -> laravel::Result<()> {
    update!(User::query().filter(User::id.eq(user.id)) {
        two_factor_secret: Some(totp::new_secret()),
        two_factor_enabled_at: None::<Timestamp>,
        two_factor_last_step: None::<i64>,
    })
    .await?;

    Ok(())
}

/// Replaces the account's recovery codes and returns the new ones, to be shown once.
async fn replace_codes(user: &User) -> laravel::Result<Vec<String>> {
    RecoveryCode::query()
        .filter(RecoveryCode::user_id.eq(user.id))
        .delete()
        .await?;
    let codes: Vec<String> = (0..RECOVERY_CODES).map(|_| totp::new_recovery_code()).collect();
    for code in &codes {
        let hash = totp::recovery_hash(code).expect("a new recovery code has the form of one");
        create!(RecoveryCode {
            user_id: user.id,
            code_hash: hash,
            created_at: laravel::now(),
        })
        .await?;
    }

    Ok(codes)
}

/// Turns two-factor sign-in on after the setup's code was right, and returns the recovery codes.
pub async fn enable(user: &User) -> laravel::Result<Vec<String>> {
    db::transaction(async |_| {
        update!(User::query().filter(User::id.eq(user.id)) {
            two_factor_enabled_at: Some(laravel::now()),
        })
        .await?;
        let codes = replace_codes(user).await?;
        AccountAuditEntry::record(user, BY_ACCOUNT, AccountAction::TwoFactorEnabled, None).await?;
        AccountAuditEntry::record(user, BY_ACCOUNT, AccountAction::RecoveryCodesMade, None).await?;

        Ok(codes)
    })
    .await
}

/// New recovery codes in place of the old ones, which stop working.
pub async fn new_codes(user: &User) -> laravel::Result<Vec<String>> {
    db::transaction(async |_| {
        let codes = replace_codes(user).await?;
        AccountAuditEntry::record(user, BY_ACCOUNT, AccountAction::RecoveryCodesMade, None).await?;

        Ok(codes)
    })
    .await
}

/// Turns two-factor sign-in off: the secret, the last step and the recovery codes go.
pub async fn disable(user: &User, actor: &str, action: AccountAction, reason: Option<&str>) -> laravel::Result<()> {
    db::transaction(async |_| {
        update!(User::query().filter(User::id.eq(user.id)) {
            two_factor_secret: None::<String>,
            two_factor_enabled_at: None::<Timestamp>,
            two_factor_last_step: None::<i64>,
        })
        .await?;
        RecoveryCode::query()
            .filter(RecoveryCode::user_id.eq(user.id))
            .delete()
            .await?;
        AccountAuditEntry::record(user, actor, action, reason).await
    })
    .await
}
