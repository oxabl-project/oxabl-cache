//! Billing: the deployment's plans (`BILLING_PLANS`), Stripe Checkout and the customer portal,
//! Stripe's signed webhook at `POST /hooks/stripe`, and the billing rules on the organization's
//! tenant (`rules`).

pub mod events;
pub mod hook;
pub mod overrides;
pub mod page;
pub mod rules;
pub mod stripe;

use laravel::http::middleware::LimitBody;
use laravel::prelude::*;

use self::hook::{BODY_BYTES_MAX, throttle_stripe_events};

/// The webhook, outside the `web` group: no session, no cookie and no CSRF check, since Stripe
/// signs each request instead.
pub fn hook_routes(route: &mut Router) {
    route
        .post("/hooks/stripe", hook::store)
        .middleware(LimitBody::bytes(BODY_BYTES_MAX))
        .middleware(throttle_stripe_events);
}

/// The billing page and its actions, under `/orgs/{org}`, for owners and billing. The two writes
/// need a recent re-authentication.
pub fn organization_routes(route: &mut Router) {
    route.middleware(page::billing_manager).group(|route| {
        route.get("/billing", page::show);
        route.middleware(page::recently_confirmed).group(|route| {
            route.post("/billing/plan", page::store);
            route.post("/billing/portal", page::portal);
        });
    });
}
