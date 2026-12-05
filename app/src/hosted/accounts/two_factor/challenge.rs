//! The second factor of a sign-in (`GET, POST /two-factor-challenge`) and of a re-authentication
//! (`GET, POST /confirm-password/two-factor`).
//!
//! A sign-in whose first factor passed (a password, or a provider) for an account with
//! two-factor sign-in keeps only the account's id and the time in the session: it is no session
//! of the account, and nothing it reaches needs one. The right code within five minutes logs the
//! account in.

use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use super::{check, wrong_code};
use crate::hosted::accounts::{account, recent};
use crate::http::handlers::sign_in_settings::Notice;
use crate::models::User;

const PENDING: &str = "two_factor_sign_in";
/// How long a sign-in waits for its code.
pub const PENDING_SECONDS: i64 = 5 * 60;
pub const CHALLENGE_PATH: &str = "/two-factor-challenge";
const EXPIRED: &str = "The sign-in took too long. Log in again.";

#[derive(Serialize, Deserialize)]
struct Pending {
    user_id: i64,
    at: i64,
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// After the first factor of a sign-in: an account without two-factor sign-in is logged in; one
/// with it waits for its code. The session gets a new id either way, so a session someone else
/// planted in the browser never holds a sign-in half done.
pub async fn first_factor_passed(auth: &Auth<User>, session: &Session, user: &User) -> laravel::Result<Redirect> {
    if user.has_two_factor() {
        session.regenerate()?;
        session.put(
            PENDING,
            Pending {
                user_id: user.id,
                at: now(),
            },
        );
        return Ok(Redirect::to(CHALLENGE_PATH));
    }
    auth.login(user).await?;
    session.regenerate_token()?;

    Ok(Redirect::intended(account::show, ()))
}

/// The account of the pending sign-in, if it is not older than five minutes.
async fn pending(session: &Session) -> laravel::Result<Option<User>> {
    let Some(pending) = session.get::<Pending>(PENDING) else {
        return Ok(None);
    };
    if now() - pending.at >= PENDING_SECONDS {
        session.forget(PENDING);
        return Ok(None);
    }

    Ok(User::find(pending.user_id).await?.filter(User::has_two_factor))
}

fn log_in_again() -> laravel::Result<Redirect> {
    inertia::flash("notice", Notice::error(EXPIRED))?;

    Ok(Redirect::to("/log-in"))
}

fn page(purpose: &str) -> Page {
    inertia::render("TwoFactorChallenge", props! { purpose => purpose })
}

#[laravel::input]
#[validate(anyone)]
pub struct Code {
    #[validate(required, max_length(64))]
    code: String,
}

pub async fn create(session: Session) -> laravel::Result<Response> {
    if pending(&session).await?.is_none() {
        return Ok(log_in_again()?.into_response());
    }

    Ok(page("sign_in").into_response())
}

pub async fn store(auth: Auth<User>, session: Session, Valid(form): Valid<Code>) -> laravel::Result<Redirect> {
    let Some(user) = pending(&session).await? else {
        return log_in_again();
    };
    if !check(&user, &form.code).await? {
        return Ok(wrong_code(CHALLENGE_PATH));
    }
    session.forget(PENDING);
    auth.login(&user).await?;
    session.regenerate_token()?;

    Ok(Redirect::intended(account::show, ()))
}

pub async fn confirm_create(Authenticated(user): Authenticated<User>, session: Session) -> Response {
    if !recent::waits_for_second_factor(&session, &user) {
        return Redirect::to("/confirm-password").into_response();
    }

    page("confirm").into_response()
}

#[laravel::input]
#[validate(authenticated)]
pub struct ConfirmCode {
    #[validate(required, max_length(64))]
    code: String,
}

pub async fn confirm_store(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Valid(form): Valid<ConfirmCode>,
) -> laravel::Result<Redirect> {
    if !recent::waits_for_second_factor(&session, &user) {
        return Ok(Redirect::to("/confirm-password"));
    }
    if !check(&user, &form.code).await? {
        return Ok(wrong_code(recent::SECOND_FACTOR_PATH));
    }

    Ok(recent::second_factor_passed(&session, &user))
}
