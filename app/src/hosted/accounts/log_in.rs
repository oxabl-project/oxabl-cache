//! `GET, POST /log-in`: an account logs in with its email and password, or goes to a provider.

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;

use super::social;
use super::two_factor::challenge;
use crate::models::User;

/// The framework's own answer to a failed `Auth::attempt`.
const FAILED: &str = "These credentials do not match our records.";

#[laravel::input]
#[validate(anyone)]
pub struct LogIn {
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    email: String,
    #[validate(required)]
    password: Password,
}

pub async fn create() -> Page {
    inertia::render("LogIn", props! { providers => social::enabled() })
}

/// A wrong email and a wrong password get the same answer, in the same time. An account with
/// two-factor sign-in is not logged in yet: it is asked for its code first.
pub async fn store(auth: Auth<User>, session: Session, Valid(form): Valid<LogIn>) -> laravel::Result<Redirect> {
    let Some(user) = auth.validate(&form.email, &form.password).await? else {
        invalid!(email => FAILED);
    };

    challenge::first_factor_passed(&auth, &session, &user).await
}
