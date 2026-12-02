use laravel::auth::Authenticate;
use laravel::prelude::*;

use crate::http::handlers::{cache, caches, sessions, sign_in, sign_in_callback, welcome};
use crate::http::member::MemberSession;
use crate::http::middleware::throttle_sign_in;

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    route.get("/sign-in", sign_in::show);
    route.get("/sign-in/callback", sign_in_callback::show);
    route.middleware(throttle_sign_in).group(|route| {
        route.post("/sign-in/start", sign_in::store);
        route.post("/sign-in/callback", sign_in_callback::store);
    });

    route.middleware(Authenticate::via::<MemberSession>()).group(|route| {
        route.get("/caches", caches::index);
        route.get("/caches/{cache}", cache::show);
        route.delete("/session", sessions::destroy);
    });

    route.fallback(async || laravel::abort(404));
}
