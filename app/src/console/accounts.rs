//! The deployer's command for an account that lost its second factor: no page and no mail resets
//! it. The reset is written to the account audit, with the reason.

use laravel::config::Section;
use laravel::console::{Console, command};

use super::operator::{account, hosted_only};
use crate::config::mode::AppMode;
use crate::hosted::accounts::two_factor::{self, BY_CONSOLE};
use crate::models::AccountAction;

/// Turn off an account's two-factor sign-in, for a person who lost both the app and the recovery codes.
#[command("account:mfa-reset")]
async fn mfa_reset(
    console: &mut Console,
    mode: Section<AppMode>,
    /// The account's email.
    email: String,
    /// Why, and how the person proved who they are, for the account audit.
    #[arg(long)]
    reason: String,
) -> laravel::Result<()> {
    hosted_only(&mode)?;
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(laravel::Error::msg("--reason needs 1 to 500 characters"));
    }
    let user = account(&email).await?;
    if !user.has_two_factor() && user.two_factor_secret.is_none() {
        console.info(format!("{email} has no two-factor sign-in."));
        return Ok(());
    }
    two_factor::disable(&user, BY_CONSOLE, AccountAction::TwoFactorReset, Some(reason)).await?;
    console.info(format!(
        "{email} has no two-factor sign-in now. It logs in with its password or a provider, and may set it up again."
    ));

    Ok(())
}
