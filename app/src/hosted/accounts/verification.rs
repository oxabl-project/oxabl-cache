//! `GET, POST /verify-email` and `GET /verify-email/{id}/{hash}`: the one page an unverified
//! account reaches, a new link, and the signed link itself (60 minutes, for the account's current
//! address only).

use laravel::auth::{EmailVerification, InvalidVerificationLink, MustVerifyEmail};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::url::InvalidSignature;

use super::account;
use crate::models::User;

const SENT: &str = "We sent a new link. It works for 60 minutes.";
const REFUSED: &str = "That link has expired, was changed, or belongs to another account. Ask for a new one.";

pub async fn notice(Authenticated(user): Authenticated<User>) -> Response {
    if user.has_verified_email() {
        return Redirect::intended(account::show, ()).into_response();
    }

    inertia::render("VerifyEmail", props! { email => &user.email }).into_response()
}

pub async fn resend(
    Authenticated(user): Authenticated<User>,
    verification: EmailVerification<User>,
) -> laravel::Result<Redirect> {
    if user.has_verified_email() {
        return Ok(Redirect::intended(account::show, ()));
    }
    verification.send_link(&user).await?;

    Ok(Redirect::to("/verify-email").with("status", SENT))
}

pub async fn verify(verification: EmailVerification<User>) -> laravel::Result<Redirect> {
    match verification.verify().await {
        Ok(_) => Ok(Redirect::intended(account::show, ()).with("status", "Your email is verified.")),
        Err(error) if error.is::<InvalidSignature>() || error.is::<InvalidVerificationLink>() => {
            Ok(Redirect::to("/verify-email").with("status", REFUSED))
        }
        Err(error) => Err(error),
    }
}
