use laravel::auth::{Authenticate, RedirectIfAuthenticated, RequireVerifiedEmail};
use laravel::prelude::*;

use super::accounts::limits::{throttle_log_in, throttle_resend, throttle_reset, throttle_sign_up, throttle_verify};
use super::accounts::recent::require_recent_auth;
use super::accounts::{
    account, confirm_password, forgot_password, log_in, log_out, password, providers, reset_password, sign_up, social,
    verification,
};

/// The account routes. Their paths stay apart from the member's cache sign-in (`/sign-in`,
/// `/session`): an account logs in at `/log-in` and out at `/log-out`.
pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/sign-up", sign_up::create);
        route.post("/sign-up", sign_up::store).middleware(throttle_sign_up);
        route.get("/log-in", log_in::create);
        route.post("/log-in", log_in::store).middleware(throttle_log_in);
        route.get("/forgot-password", forgot_password::create);
        route
            .post("/forgot-password", forgot_password::store)
            .middleware(throttle_reset);
        route.get("/reset-password/{token}", reset_password::show);
        route.get("/reset-password", reset_password::create);
        route
            .post("/reset-password", reset_password::store)
            .middleware(throttle_reset);
        route.get("/auth/{provider}/redirect", social::redirect);
    });
    // Also the way back from linking a provider and from confirming with one, so not guests only.
    route
        .get("/auth/{provider}/callback", social::callback)
        .middleware(throttle_log_in);

    route.middleware(Authenticate).group(|route| {
        route.post("/log-out", log_out::store);
        route.get("/verify-email", verification::notice);
        route
            .post("/verify-email", verification::resend)
            .middleware(throttle_resend);
        route
            .get("/verify-email/{id}/{hash}", verification::verify)
            .middleware(throttle_verify);

        route.middleware(RequireVerifiedEmail).group(|route| {
            route.get("/account", account::show);
            route.put("/account", account::update);
            route.put("/account/password", password::update);
            route.get("/confirm-password", confirm_password::create);
            route
                .post("/confirm-password", confirm_password::store)
                .middleware(throttle_log_in);
            route.post("/confirm-password/{provider}", confirm_password::provider);

            route.middleware(require_recent_auth).group(|route| {
                route.post("/account/providers/{provider}", providers::store);
                route.delete("/account/providers/{provider}", providers::destroy);
            });
        });
    });
}
