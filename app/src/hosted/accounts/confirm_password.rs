//! `GET, POST /confirm-password` and `POST /confirm-password/{provider}`: the recent
//! re-authentication. An account with a password types it; an account without one signs in again
//! with a provider it is linked to. An account with two-factor sign-in then gives its code
//! (`two_factor::challenge`).

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;

use super::recent;
use super::social::{self, Known, Purpose};
use crate::models::{SocialAccount, User};

/// The linked providers that are set up, for an account without a password.
async fn confirm_with(user: &User) -> laravel::Result<Vec<Known>> {
    if user.has_password() {
        return Ok(Vec::new());
    }
    let linked = SocialAccount::query()
        .filter(SocialAccount::user_id.eq(user.id))
        .get()
        .await?;

    Ok(social::enabled()
        .into_iter()
        .filter(|known| linked.iter().any(|account| account.provider == known.id))
        .collect())
}

pub async fn create(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    Ok(inertia::render(
        "ConfirmPassword",
        props! {
            has_password => user.has_password(),
            providers => confirm_with(&user).await?,
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct Confirm {
    #[validate(required)]
    password: Password,
}

pub async fn store(auth: Auth<User>, session: Session, Valid(form): Valid<Confirm>) -> laravel::Result<Redirect> {
    let Some(user) = auth.user().await? else {
        return Err(laravel::abort(401));
    };
    if !auth.check_password(&form.password).await? {
        invalid!(password => "The password is incorrect.");
    }

    Ok(recent::first_factor_passed(&session, &user))
}

/// Starts a fresh sign-in with a linked provider; its way back records the confirmation.
pub async fn provider(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Params(name): Params<String>,
) -> laravel::Result<Redirect> {
    let Some(known) = confirm_with(&user).await?.into_iter().find(|known| known.id == name) else {
        return Err(laravel::abort(404));
    };

    social::start(&session, known.provider(), Purpose::Confirm { user_id: user.id })
}
