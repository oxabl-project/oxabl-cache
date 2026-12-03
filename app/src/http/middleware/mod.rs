mod handle_inertia_requests;
mod page_lockdown;

use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

use crate::config::sign_in::SignInLimits;

pub use handle_inertia_requests::HandleInertiaRequests;
pub use page_lockdown::{PageConnectSrc, content_security_policy, static_content_security_policy};

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}

/// Limits sign-in attempts from one address to `SIGN_IN_ATTEMPTS_PER_MINUTE`.
#[middleware]
pub async fn throttle_sign_in(request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<SignInLimits>().attempts_per_minute;

    Throttle::per_minute(limit)
        .bucket("sign-in")
        .handle(request, next)
        .await
}
