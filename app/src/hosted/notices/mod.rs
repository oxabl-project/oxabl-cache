//! Notices: the cache server's events, received at `POST /hooks/cache`, become short mails to the
//! people of the organization that owns the event's tenant, by role, as each person chose on
//! `/orgs/{org}/notices`.

pub mod hook;
pub mod mail;
pub mod preferences;
pub mod send;

use laravel::http::middleware::LimitBody;
use laravel::prelude::*;

use self::hook::{BODY_BYTES_MAX, throttle_cache_events};

/// The hook, outside the `web` group: no session, no cookie and no CSRF check, since the server
/// signs each request instead.
pub fn hook_routes(route: &mut Router) {
    route
        .post("/hooks/cache", hook::store)
        .middleware(LimitBody::bytes(BODY_BYTES_MAX))
        .middleware(throttle_cache_events);
}
