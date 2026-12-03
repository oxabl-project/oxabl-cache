//! `GET /reset-password/{token}`, `GET, POST /reset-password`: the link from the reset mail, and
//! the form that sets the new password.
//!
//! The link's token goes into the encrypted session at once, and the browser moves on to
//! `/reset-password`: the token is then in no page, no prop and no later address.

use laravel::auth::Passwords;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use serde::{Deserialize, Serialize};

use crate::models::User;

const PENDING: &str = "password_reset";

#[derive(Serialize, Deserialize)]
struct Pending {
    token: String,
    email: String,
}

#[laravel::query]
pub struct ResetLink {
    #[default]
    email: String,
}

pub async fn show(
    session: Session,
    Params(token): Params<String>,
    Query(ResetLink { email }): Query<ResetLink>,
) -> Redirect {
    session.put(PENDING, Pending { token, email });

    Redirect::to("/reset-password")
}

/// The form, or why there is none: no link was opened, or it expired or was used.
pub async fn create(session: Session, passwords: Passwords<User>) -> laravel::Result<Page> {
    let (state, email) = match session.get::<Pending>(PENDING) {
        None => ("missing", None),
        Some(pending) if passwords.validate(&pending.email, &pending.token).await?.is_some() => {
            ("ready", Some(pending.email))
        }
        Some(_) => {
            session.forget(PENDING);
            ("expired", None)
        }
    };

    Ok(inertia::render(
        "ResetPassword",
        props! { state => state, email => email },
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct NewPassword {
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Sets the password once: the framework takes the token out as it does. Every session of the
/// account ends, and the person logs in with the new password.
pub async fn store(
    session: Session,
    passwords: Passwords<User>,
    Valid(form): Valid<NewPassword>,
) -> laravel::Result<Redirect> {
    let Some(pending) = session.get::<Pending>(PENDING) else {
        return Ok(Redirect::to("/reset-password"));
    };
    match passwords.reset(&pending.email, &pending.token, &form.password).await {
        Ok(_) => {
            session.forget(PENDING);
            Ok(Redirect::to("/log-in").with("status", "Your password is reset. Log in with it."))
        }
        Err(error) if error.is::<InvalidInput>() => {
            session.forget(PENDING);
            Ok(Redirect::to("/reset-password"))
        }
        Err(error) => Err(error),
    }
}
