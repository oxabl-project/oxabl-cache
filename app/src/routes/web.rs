use laravel::auth::Authenticate;
use laravel::prelude::*;

use crate::http::handlers::{
    access_policies, cache, cache_quota, caches, owner, owner_scope, sessions, sign_in, sign_in_callback,
    sign_in_clients, sign_in_proof, sign_in_proof_token, sign_in_settings, welcome,
};
use crate::http::member::MemberSession;
use crate::http::middleware::throttle_sign_in;

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);
    route.fallback(async || laravel::abort(404));
}

/// The member's pages: the cache sign-in, the caches and a new one, one cache with its owner
/// routes, and the sign-in settings. Self-hosted they are at the root; hosted, under an organization's prefix.
pub fn member_routes(route: &mut Router) {
    route.get("/sign-in", sign_in::show);
    route.get("/sign-in/callback", sign_in_callback::show);
    route.middleware(throttle_sign_in).group(|route| {
        route.post("/sign-in/start", sign_in::store);
        route.post("/sign-in/callback", sign_in_callback::store);
    });

    route.middleware(Authenticate::via::<MemberSession>()).group(|route| {
        route.get("/caches", caches::index);
        route.post("/caches", caches::store);
        route.get("/caches/{cache}", cache::show);
        route.post("/caches/{cache}/owner-scope", owner_scope::store);
        route.put("/caches/{cache}/quota", cache_quota::update);
        route.delete("/caches/{cache}/quota", cache_quota::destroy);
        route.get("/caches/{cache}/owner/join-requests", owner::join_requests::index);
        route.post(
            "/caches/{cache}/owner/join-requests/{id}/state",
            owner::join_request_state::store,
        );
        route.get("/caches/{cache}/owner/roster", owner::roster::show);
        route.put("/caches/{cache}/owner/roster", owner::roster::update);
        route.get("/caches/{cache}/owner/vault", owner::vault::show);
        route.put("/caches/{cache}/owner/vault", owner::vault::update);
        route.post("/caches/{cache}/owner/owner-keys", owner::owner_keys::store);
        route.delete("/session", sessions::destroy);

        route.get("/settings/sign-in", sign_in_settings::show);
        route.put("/settings/sign-in", sign_in_settings::update);
        route.delete("/settings/sign-in", sign_in_settings::destroy);
        route.delete("/settings/sign-in/proof", sign_in_proof::destroy);
        route.put("/settings/sign-in/clients/{flow}", sign_in_clients::update);
        route.delete("/settings/sign-in/clients/{flow}", sign_in_clients::destroy);
        route.post("/settings/sign-in/access-policies", access_policies::store);
        route.delete("/settings/sign-in/access-policies/{name}", access_policies::destroy);
        route.middleware(throttle_sign_in).group(|route| {
            route.post("/settings/sign-in/proof", sign_in_proof::store);
            route.post("/settings/sign-in/proof/token", sign_in_proof_token::store);
        });
    });
}
