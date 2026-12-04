//! The throttles of organizations: invitations sent by one account, and invitation links opened
//! and accepted from one address.

use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

use crate::config::accounts::AccountLimits;
use crate::config::organizations::OrganizationLimits;
use crate::models::User;

/// New invitations and resends, counted for each account, whatever its address.
#[middleware]
pub async fn throttle_invitations(request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<OrganizationLimits>().invitations_per_hour;
    let user: Option<User> = request.user().await?;
    let Some(user) = user else {
        return Err(laravel::abort(404));
    };

    Throttle::per_hour(limit)
        .bucket("invitations")
        .by(user.id.to_string())
        .handle(request, next)
        .await
}

/// The invitation page and its acceptance, counted for each address.
#[middleware]
pub async fn throttle_acceptance(request: Request, next: Next) -> laravel::Result<Response> {
    let limit = laravel::config().section::<AccountLimits>().attempts_per_minute;
    let address = request.ip().to_string();

    Throttle::per_minute(limit)
        .bucket("invitation-accept")
        .by(address)
        .handle(request, next)
        .await
}
