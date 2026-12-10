//! `PUT /account/password`: a new password. An account with a password names the current one; an
//! account made through a provider sets its first one after a recent re-authentication.

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::prelude::*;
use laravel::validation::invalid;

use super::recent;
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct NewPassword {
    current_password: Option<Password>,
    #[validate(required, password, confirmed)]
    password: Password,
}

/// The other sessions of the account end; this one goes on under a new id.
pub async fn update(
    auth: Auth<User>,
    Authenticated(user): Authenticated<User>,
    session: Session,
    Valid(form): Valid<NewPassword>,
) -> laravel::Result<Redirect> {
    if user.has_password() {
        let matches = match &form.current_password {
            Some(current) => auth.check_password(current).await?,
            None => false,
        };
        if !matches {
            invalid!(current_password => "The password is incorrect.");
        }
    } else if !recent::is_recent(&session, &user) {
        recent::hold_secret_write(
            &session,
            &user,
            "put",
            "/account/password",
            "/account",
            &["password", "password_confirmation"],
        );
        return Ok(Redirect::to("/confirm-password"));
    }
    auth.update_password(&form.password).await?;

    Ok(Redirect::to("/account").with("status", "Your password is changed."))
}
