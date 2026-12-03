use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

use crate::config::mode::AppMode;
use crate::http::member::Member;
use crate::models::User;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let session = request.session().ok();
        let shared = props! {
            name => laravel::config().app.name.clone(),
            status => session.and_then(|session| session.get::<String>("status")),
            signed_in => session.is_some_and(Member::is_signed_in),
        };
        // Self-hosted there is no session guard and no account, and the props stay as they were.
        if !laravel::config().section::<AppMode>().hosted || session.is_none() {
            return Ok(shared);
        }
        let account: Option<User> = request.user().await?;

        Ok(shared.with("logged_in", account.is_some()))
    }

    /// Every page is encrypted in the browser's history, so Back after sign-out shows nothing.
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
