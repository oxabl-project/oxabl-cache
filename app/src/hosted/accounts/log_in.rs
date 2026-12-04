//! `GET, POST /log-in`: an account logs in with its email and password, or goes to a provider.

use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use super::{account, social};
use crate::models::User;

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

/// A wrong email and a wrong password get the same answer, in the same time.
pub async fn store(auth: Auth<User>, session: Session, Valid(form): Valid<LogIn>) -> laravel::Result<Redirect> {
    auth.attempt(&form.email, &form.password).await?;
    session.regenerate_token()?;

    Ok(Redirect::intended(account::show, ()))
}
