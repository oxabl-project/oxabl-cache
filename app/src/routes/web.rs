use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::{caches, sessions, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.get("/caches", caches::index);
    route
        .post("/session", sessions::store)
        .middleware(Throttle::per_minute(10).bucket("sign-in"));
    route.delete("/session", sessions::destroy);

    route.fallback(async || laravel::abort(404));
}
