//! The hosted service. Nothing here exists unless `HOSTED=true` (`AppMode::hosted`): the session
//! guard, the account and organization pages, their routes and their marks are registered only
//! then, so a self-hosted install answers each path with the 404 fallback.

pub mod accounts;
pub mod billing;
pub mod identity_provider;
pub mod notices;
pub mod organizations;
mod routes;
pub mod teardown;
pub mod usage;

use laravel::auth::{__PageKind, AuthConfig};
use laravel::model;

use crate::models::User;

pub use routes::routes;

/// The hooks, outside the `web` group: the cache server's event sink and Stripe's webhook.
pub fn hook_routes(route: &mut laravel::prelude::Router) {
    notices::hook_routes(route);
    billing::hook_routes(route);
}

/// The application's one session guard, for accounts, and the pages it sends people to.
///
/// The pages are marked here rather than with `#[laravel::auth::page(..)]`: the attribute marks a
/// page in every mode, and a marked page without a route stops a self-hosted install from serving.
pub fn register_auth(auth: &mut AuthConfig) {
    auth.session::<model::Users<User>>();

    let location = concat!(file!(), ":", line!());
    auth.__page(__PageKind::Login, accounts::log_in::create, location);
    auth.__page(__PageKind::Home, accounts::account::show, location);
    auth.__page(__PageKind::VerificationNotice, accounts::verification::notice, location);
    auth.__page(__PageKind::VerifyEmail, accounts::verification::verify, location);
}
