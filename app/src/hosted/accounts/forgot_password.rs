//! `GET, POST /forgot-password`: a reset link by email. The answer is the same whether or not an
//! account has the address, and a second request within a minute sends nothing.

use laravel::auth::{Passwords, ResetPasswordEmail};
use laravel::inertia::{self, Page, props};
use laravel::mail;
use laravel::prelude::*;

use super::reset_password;
use crate::models::User;

pub const SENT: &str =
    "If an account has that email, we sent it a link to reset the password. It works for 60 minutes.";

#[laravel::input]
#[validate(anyone)]
pub struct ForgotPassword {
    #[transform(lowercase)]
    #[validate(required, email, max_length(255))]
    email: String,
}

pub async fn create() -> Page {
    inertia::render("ForgotPassword", props! {})
}

pub async fn store(passwords: Passwords<User>, Valid(form): Valid<ForgotPassword>) -> laravel::Result<Redirect> {
    // The framework stores the token as an HMAC, for 60 minutes, and takes it out when it is used.
    passwords
        .send_reset_link_with(&form.email, async |user, token| {
            let url = route!(reset_password::show, token = &token, email = &form.email)?;

            mail::to(&user).queue(ResetPasswordEmail { url, token }).await
        })
        .await?;

    Ok(Redirect::to("/forgot-password").with("status", SENT))
}
