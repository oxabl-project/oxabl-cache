//! The deployer's commands for the operator role of the hosted service: no page grants or revokes
//! it. Each change is written to the console audit, with the account and the reason. The console
//! refuses an operator without two-factor sign-in, so a grant warns when the account has none.

use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::db;
use laravel::model::update;
use laravel::time::Timestamp;
use serde_json::json;

use crate::config::mode::AppMode;
use crate::hosted::accounts::two_factor::settings::SETTINGS_PATH as TWO_FACTOR_SETTINGS;
use crate::models::{Actor, ConsoleAction, ConsoleAuditEntry, ConsoleRecord, User};

const SELF_HOSTED: &str = "the operator role belongs to the hosted service (HOSTED=true); self-hosted, the console's \
                           operators are the administrators of OPERATOR_TENANT on the cache server";

pub(super) fn hosted_only(mode: &AppMode) -> laravel::Result<()> {
    match mode.hosted {
        true => Ok(()),
        false => Err(laravel::Error::msg(SELF_HOSTED)),
    }
}

pub(super) async fn account(email: &str) -> laravel::Result<User> {
    User::first_where(User::email.eq(email))
        .await?
        .ok_or_else(|| laravel::Error::msg(format!("no account has the email {email}")))
}

async fn set_role(user: &User, since: Option<Timestamp>, action: ConsoleAction, reason: &str) -> laravel::Result<()> {
    db::transaction(async |_| {
        update!(User::query().filter(User::id.eq(user.id)) {
            operator_since: since,
            updated_at: laravel::now(),
        })
        .await?;
        ConsoleAuditEntry::record(ConsoleRecord {
            actor: &Actor::command(),
            action,
            tenant: None,
            organization: None,
            before: json!({ "account": user.email, "operator": user.operator_since.is_some() }),
            after: json!({ "account": user.email, "operator": since.is_some() }),
            reason,
        })
        .await
    })
    .await
}

/// Make an account an operator of the console. Its email must be verified.
#[command("operator:grant")]
async fn grant(
    console: &mut Console,
    mode: Section<AppMode>,
    /// The account's email.
    email: String,
    /// Why, for the console audit.
    #[arg(long, default_value = "granted with operator:grant")]
    reason: String,
) -> laravel::Result<()> {
    hosted_only(&mode)?;
    let user = account(&email).await?;
    if user.email_verified_at.is_none() {
        return Err(laravel::Error::msg(format!(
            "{email} has not verified its email; an operator must"
        )));
    }
    if user.operator_since.is_some() {
        console.info(format!("{email} is an operator already."));
    } else {
        set_role(
            &user,
            Some(Timestamp::from(laravel::now())),
            ConsoleAction::OperatorGranted,
            &reason,
        )
        .await?;
        console.info(format!("{email} is an operator of the console now."));
    }
    if !user.has_two_factor() {
        console.warn(format!(
            "{email} has no two-factor sign-in: the console refuses it until it turns it on at {TWO_FACTOR_SETTINGS}."
        ));
    }

    Ok(())
}

/// Take the operator role from an account.
#[command("operator:revoke")]
async fn revoke(
    console: &mut Console,
    mode: Section<AppMode>,
    /// The account's email.
    email: String,
    /// Why, for the console audit.
    #[arg(long, default_value = "revoked with operator:revoke")]
    reason: String,
) -> laravel::Result<()> {
    hosted_only(&mode)?;
    let user = account(&email).await?;
    if user.operator_since.is_none() {
        console.info(format!("{email} is not an operator."));
        return Ok(());
    }
    set_role(&user, None, ConsoleAction::OperatorRevoked, &reason).await?;
    console.info(format!("{email} is no longer an operator."));

    Ok(())
}

/// List the operators of the console.
#[command("operator:list")]
async fn list(console: &mut Console, mode: Section<AppMode>) -> laravel::Result<()> {
    hosted_only(&mode)?;
    let operators = User::query()
        .filter(User::operator_since.is_not_null())
        .order_by(User::email.asc())
        .get()
        .await?;
    if operators.is_empty() {
        console.info("No account is an operator.");
    }
    for operator in operators {
        let since = operator.operator_since.map(|at| at.to_string()).unwrap_or_default();
        let verified = match operator.email_verified_at {
            Some(_) => "",
            None => " (email not verified: refused by the console)",
        };
        let two_factor = match operator.has_two_factor() {
            true => "",
            false => " (no two-factor sign-in: refused by the console)",
        };
        console.info(format!("{} since {since}{verified}{two_factor}", operator.email));
    }

    Ok(())
}
