mod handle_inertia_requests;
mod page_lockdown;

use laravel::http::{Next, middleware};
use laravel::prelude::*;

pub use handle_inertia_requests::HandleInertiaRequests;
pub use page_lockdown::{content_security_policy, static_content_security_policy};

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}
