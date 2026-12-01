use laravel::auth::Authenticate;
use laravel::prelude::*;

use crate::http::guards::Bearer;
use crate::http::handlers::me;

/// The cache protocol (docs/protocol.md), under `/v1`.
pub fn routes(route: &mut Router) {
    route.middleware(Authenticate::via::<Bearer>()).group(|route| {
        route.get("/me", me::show);
    });
}
