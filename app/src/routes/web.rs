use laravel::auth::Authenticate;
use laravel::prelude::*;

use crate::http::handlers::{
    access_policies, cache, caches, sessions, sign_in, sign_in_callback, sign_in_proof, sign_in_proof_token,
    sign_in_settings, welcome,
};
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

        route.get("/settings/sign-in", sign_in_settings::show);
        route.put("/settings/sign-in", sign_in_settings::update);
        route.delete("/settings/sign-in", sign_in_settings::destroy);
        route.delete("/settings/sign-in/proof", sign_in_proof::destroy);
        route.post("/settings/sign-in/access-policies", access_policies::store);
        route.delete("/settings/sign-in/access-policies/{name}", access_policies::destroy);
        route.middleware(throttle_sign_in).group(|route| {
            route.post("/settings/sign-in/proof", sign_in_proof::store);
            route.post("/settings/sign-in/proof/token", sign_in_proof_token::store);
        });
    });

    route.fallback(async || laravel::abort(404));
}
