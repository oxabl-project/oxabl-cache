use laravel::auth::{Authenticate, RedirectIfAuthenticated, RequireVerifiedEmail};
use laravel::prelude::*;

use super::accounts::limits::{
    throttle_log_in, throttle_resend, throttle_reset, throttle_sign_up, throttle_two_factor, throttle_verify,
};
use super::accounts::recent::require_recent_auth;
use super::accounts::two_factor::{challenge, settings as two_factor};
use super::accounts::{
    account, confirm_password, forgot_password, log_in, log_out, password, providers, reset_password, sign_up, social,
    verification,
};
use super::billing;
use super::identity_provider::{owner_recently_confirmed, sign_in as wizard_sign_in, tenant, wizard};
use super::notices::preferences as notice_preferences;
use super::organizations::limits::{throttle_acceptance, throttle_invitations};
use super::organizations::{
    accept, audit_log, deletion, home, in_organization, invitation_resends, invitations, list, members,
};
use crate::http::middleware::throttle_sign_in;
use crate::routes::web::member_routes;

/// The account and organization routes. An account logs in at `/log-in` and out at `/log-out`;
/// the member's cache sign-in and pages are each organization's, under `/orgs/{org}`.
pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/sign-up", sign_up::create);
        route.post("/sign-up", sign_up::store).middleware(throttle_sign_up);
        route.get("/log-in", log_in::create);
        route.post("/log-in", log_in::store).middleware(throttle_log_in);
        route.get("/two-factor-challenge", challenge::create);
        route
            .post("/two-factor-challenge", challenge::store)
            .middleware(throttle_two_factor);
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
    // The invitation's link, for a guest too: it keeps the token and moves on to `/invitation`.
    route
        .get("/invitations/{token}", accept::show)
        .middleware(throttle_acceptance);

    route.middleware(Authenticate).group(|route| {
        route.post("/log-out", log_out::store);
        route.get("/verify-email", verification::notice);
        route
            .post("/verify-email", verification::resend)
            .middleware(throttle_resend);
        route
            .get("/verify-email/{id}/{hash}", verification::verify)
            .middleware(throttle_verify);
        // An account that has not verified its email is told so here, not sent away.
        route.middleware(throttle_acceptance).group(|route| {
            route.get("/invitation", accept::create);
            route.post("/invitation", accept::store);
        });

        route.middleware(RequireVerifiedEmail).group(|route| {
            route.get("/account", account::show);
            route.put("/account", account::update);
            route.put("/account/password", password::update);
            route.get("/confirm-password", confirm_password::create);
            route
                .post("/confirm-password", confirm_password::store)
                .middleware(throttle_log_in);
            route.get("/confirm-password/two-factor", challenge::confirm_create);
            route
                .post("/confirm-password/two-factor", challenge::confirm_store)
                .middleware(throttle_two_factor);
            route.post("/confirm-password/{provider}", confirm_password::provider);

            route.middleware(require_recent_auth).group(|route| {
                route.post("/account/providers/{provider}", providers::store);
                route.delete("/account/providers/{provider}", providers::destroy);
                route.get("/account/two-factor", two_factor::show);
                route.post("/account/two-factor", two_factor::store);
                route.delete("/account/two-factor", two_factor::destroy);
                route.get("/account/two-factor/qr.svg", two_factor::qr);
                route.get("/account/two-factor/confirmation", two_factor::back_to_settings);
                route
                    .post("/account/two-factor/confirmation", two_factor::confirm)
                    .middleware(throttle_two_factor);
                route.get("/account/two-factor/recovery-codes", two_factor::back_to_settings);
                route.post("/account/two-factor/recovery-codes", two_factor::recovery_codes);
            });

            route.get("/orgs", list::index);
            route.get("/orgs/create", list::create);
            route.post("/orgs", list::store);
            route.middleware(in_organization).group(organization_routes);
        });
    });
}

/// An organization's pages. A person who is not a member gets 404 on each.
fn organization_routes(route: &mut Router) {
    route.get("/orgs/{org}", home::show);
    route.prefix("/orgs/{org}").group(|route| {
        route.get("/members", members::index);
        route.put("/members/{membership}", members::update);
        route.delete("/members/{membership}", members::destroy);
        route.get("/invitations", invitations::index);
        route
            .post("/invitations", invitations::store)
            .middleware(throttle_invitations);
        route.delete("/invitations/{invitation}", invitations::destroy);
        route
            .post("/invitations/{invitation}/resend", invitation_resends::store)
            .middleware(throttle_invitations);
        route.get("/audit-log", audit_log::index);
        route.get("/notices", notice_preferences::show);
        billing::organization_routes(route);
        route.put("/notices", notice_preferences::update);
        route.middleware(deletion::owner_recently_confirmed).group(|route| {
            route.get("/deletion", deletion::show);
            route.post("/deletion", deletion::store);
        });
        route.middleware(owner_recently_confirmed).group(|route| {
            route.get("/identity-provider", wizard::show);
            route.delete("/identity-provider", wizard::destroy);
            route.post("/identity-provider/pair", wizard::store);
            route.post("/identity-provider/tenant", tenant::store);
            route.middleware(throttle_sign_in).group(|route| {
                route.post("/identity-provider/start", wizard_sign_in::start);
                route.post("/identity-provider/token", wizard_sign_in::token);
            });
        });

        member_routes(route);
    });
}
