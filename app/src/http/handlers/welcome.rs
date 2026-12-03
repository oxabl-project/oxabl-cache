use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::config::mode::AppMode;
use crate::models::User;

/// The home page. Hosted, it offers sign-up and log-in to a guest and the account page to an
/// account; self-hosted, it has nothing to offer.
pub async fn show(request: Request) -> laravel::Result<Page> {
    if !laravel::config().section::<AppMode>().hosted {
        return Ok(inertia::render("Welcome", props! {}));
    }
    let account: Option<User> = request.user().await?;

    Ok(inertia::render(
        "Welcome",
        props! { hosted => true, account => account.map(|user| user.name) },
    ))
}
