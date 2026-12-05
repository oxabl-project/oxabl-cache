//! The throttles of the account forms: one bucket each, counted by the client's address whether
//! or not someone is logged in. A refusal is the framework's `429` page.

use laravel::http::middleware::Throttle;
use laravel::http::{Middleware, Next, middleware};
use laravel::prelude::*;

use crate::config::accounts::AccountLimits;

async fn throttle(bucket: &'static str, request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<AccountLimits>().attempts_per_minute;
    let address = request.ip().to_string();

    Throttle::per_minute(limit)
        .bucket(bucket)
        .by(address)
        .handle(request, next)
        .await
}

#[middleware]
pub async fn throttle_sign_up(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-sign-up", request, next).await
}

/// Log-in with a password or a provider, and the password confirmation.
#[middleware]
pub async fn throttle_log_in(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-log-in", request, next).await
}

#[middleware]
pub async fn throttle_reset(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-reset", request, next).await
}

#[middleware]
pub async fn throttle_resend(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-resend", request, next).await
}

#[middleware]
pub async fn throttle_verify(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-verify", request, next).await
}

/// The second factor of a sign-in and of a re-authentication. Each account has its own limit too
/// (`two_factor::check`).
#[middleware]
pub async fn throttle_two_factor(request: Request, next: Next) -> laravel::Result<Response> {
    throttle("account-two-factor", request, next).await
}
