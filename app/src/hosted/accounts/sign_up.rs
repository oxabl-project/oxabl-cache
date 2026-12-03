//! `GET, POST /sign-up`: a new account with a name, an email and a password. The account is
//! logged in at once and can reach only the "verify your email" page until the link is opened.

use laravel::auth::{Auth, EmailVerification};
use laravel::hash::Password;
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;

use super::social;
use crate::models::User;

#[laravel::input]
#[validate(anyone)]
pub struct SignUp {
    #[validate(required, max_length(255))]
    name: String,
    #[transform(lowercase)]
    #[validate(required, email, max_length(255), unique(User::email))]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn create() -> Page {
    inertia::render("SignUp", props! { providers => social::enabled() })
}

pub async fn store(
    auth: Auth<User>,
    session: Session,
    verification: EmailVerification<User>,
    Valid(form): Valid<SignUp>,
) -> laravel::Result<Redirect> {
    let user = create!(User {
        name: &form.name,
        email: &form.email,
        password: &form.password,
    })
    .await?;

    auth.login(&user).await?;
    session.regenerate_token()?;
    verification.send_link(&user).await?;

    Ok(Redirect::to("/verify-email"))
}
