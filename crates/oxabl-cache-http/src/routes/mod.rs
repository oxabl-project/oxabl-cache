//! The routers of the three listeners.

mod admin;
mod admin_invite;
mod cache_info;
mod commit;
mod dictionary;
mod health;
mod join_requests;
mod login_config;
mod lookup;
mod me;
mod metrics_page;
mod objects;
mod purge;
mod range;
mod reports;
mod roster;
mod sample;
mod served;
mod session;
mod telemetry;
mod tenant;
mod uploads;
mod urls;
mod vault;
mod versioned;
mod webhooks;

use crate::app::{App, Backend};
use crate::envelope::{envelope, label_route};
use crate::public_admin::gate;
use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{delete, get, post, put};
use std::sync::Arc;

pub(crate) use admin::scope_of as admin_scope_of;

/// An explicit fallback keeps unmatched paths inside the envelope: a router merged with this
/// one would otherwise answer them with its own bare 404.
async fn unmatched() -> axum::http::StatusCode {
    axum::http::StatusCode::NOT_FOUND
}

fn wrap<B: Backend>(routes: Router<Arc<App<B>>>, app: Arc<App<B>>) -> Router {
    routes
        .fallback(unmatched)
        .route_layer(from_fn(label_route))
        .layer(from_fn_with_state(Arc::clone(&app), envelope::<B>))
        .with_state(app)
}

/// The public listener: authentication, the data plane and tenant administration; with
/// `admin_on_public`, also the operator API for scoped tokens and `/metrics` behind its token.
pub fn public_router<B: Backend>(app: Arc<App<B>>) -> Router {
    let mut routes = Router::new()
        .route("/v1/health", get(health::public))
        .route("/v1/auth/oidc", post(session::oidc::<B>))
        .route("/v1/auth/session", delete(session::revoke::<B>))
        .route("/v1/auth/login-config", get(login_config::get::<B>))
        .route("/v1/auth/admin-invite", post(admin_invite::redeem::<B>))
        .route("/v1/me", get(me::get::<B>))
        .route("/v1/caches/{cache}", get(cache_info::get::<B>))
        .route(
            "/v1/caches/{cache}/roster",
            get(roster::get::<B>).put(roster::put::<B>),
        )
        .route(
            "/v1/caches/{cache}/dictionary",
            get(dictionary::get::<B>).put(dictionary::put::<B>),
        )
        .route("/v1/caches/{cache}/lookup", post(lookup::post::<B>))
        .route("/v1/caches/{cache}/sample", get(sample::get::<B>))
        .route("/v1/caches/{cache}/uploads", post(uploads::post::<B>))
        .route(
            "/v1/caches/{cache}/objects/{pack}",
            put(objects::put::<B>).get(objects::get::<B>),
        )
        .route(
            "/v1/caches/{cache}/packs/{pack}/commit",
            post(commit::post::<B>),
        )
        .route("/v1/caches/{cache}/urls", post(urls::post::<B>))
        .route("/v1/caches/{cache}/reports", post(reports::post::<B>))
        .route("/v1/caches/{cache}/purge", post(purge::post::<B>))
        .route(
            "/v1/caches/{cache}/join-requests",
            get(join_requests::list::<B>).post(join_requests::post::<B>),
        )
        .route(
            "/v1/caches/{cache}/join-requests/{id}/state",
            post(join_requests::decide::<B>),
        )
        .route(
            "/v1/caches/{cache}/vault",
            get(vault::get::<B>)
                .put(vault::put::<B>)
                .delete(vault::delete::<B>),
        )
        .route(
            "/v1/caches/{cache}/webhooks",
            get(webhooks::list::<B>).post(webhooks::create::<B>),
        )
        .route(
            "/v1/caches/{cache}/webhooks/{id}",
            delete(webhooks::delete::<B>).patch(webhooks::patch::<B>),
        )
        .route(
            "/v1/caches/{cache}/telemetry",
            get(telemetry::get::<B>).post(telemetry::post::<B>),
        )
        .route(
            "/v1/tenant/caches",
            get(tenant::caches::list::<B>).post(tenant::caches::create::<B>),
        )
        .route(
            "/v1/tenant/caches/{cache}",
            delete(tenant::caches::delete::<B>),
        )
        .route(
            "/v1/tenant/caches/{cache}/quota",
            put(tenant::caches::put_quota::<B>),
        )
        .route(
            "/v1/tenant/caches/{cache}/owner-keys",
            get(tenant::owner_keys::get::<B>).put(tenant::owner_keys::put::<B>),
        )
        .route(
            "/v1/tenant/tokens",
            get(tenant::tokens::list::<B>).post(tenant::tokens::create::<B>),
        )
        .route(
            "/v1/tenant/tokens/{id}",
            delete(tenant::tokens::revoke::<B>),
        )
        .route(
            "/v1/tenant/users",
            get(tenant::users::list::<B>).post(tenant::users::create::<B>),
        )
        .route("/v1/tenant/users/{id}", delete(tenant::users::delete::<B>))
        .route(
            "/v1/tenant/grants",
            get(tenant::grants::list::<B>).put(tenant::grants::put::<B>),
        )
        .route(
            "/v1/tenant/admin-invites",
            get(tenant::admin_invites::list::<B>).post(tenant::admin_invites::create::<B>),
        )
        .route(
            "/v1/tenant/admin-invites/{id}",
            delete(tenant::admin_invites::revoke::<B>),
        )
        .route(
            "/v1/tenant/oidc/issuers",
            get(tenant::oidc::list_issuers::<B>)
                .post(tenant::oidc::add_issuer::<B>)
                .delete(tenant::oidc::delete_issuer::<B>),
        )
        .route(
            "/v1/tenant/oidc/policies",
            get(tenant::oidc::list_policies::<B>)
                .post(tenant::oidc::add_policy::<B>)
                .delete(tenant::oidc::delete_policy::<B>),
        )
        .route(
            "/v1/tenant/access-policies",
            get(tenant::sign_in::list_policies::<B>)
                .post(tenant::sign_in::add_policy::<B>)
                .delete(tenant::sign_in::delete_policy::<B>),
        )
        .route(
            "/v1/tenant/sign-in",
            get(tenant::sign_in::get_sign_in::<B>)
                .put(tenant::sign_in::put_sign_in::<B>)
                .delete(tenant::sign_in::delete_sign_in::<B>),
        )
        .route(
            "/v1/tenant/sign-in/clients/{flow}",
            put(tenant::sign_in::put_flow_client::<B>)
                .delete(tenant::sign_in::delete_flow_client::<B>),
        )
        .route("/v1/tenant/usage", get(tenant::usage::get::<B>));
    if let Some(public) = &app.public_admin {
        routes = routes.merge(admin_routes::<B>());
        if public.serves_metrics() {
            routes = routes.route("/metrics", get(metrics_page::public::<B>));
        }
    }
    routes
        .fallback(unmatched)
        .route_layer(from_fn(label_route))
        .layer(from_fn_with_state(Arc::clone(&app), gate::<B>))
        .layer(from_fn_with_state(Arc::clone(&app), envelope::<B>))
        .with_state(app)
}

/// The operator listener.
pub fn admin_router<B: Backend>(app: Arc<App<B>>) -> Router {
    wrap(admin_routes::<B>(), app)
}

fn admin_routes<B: Backend>() -> Router<Arc<App<B>>> {
    Router::new()
        .route(
            "/admin/v1/tenants",
            get(admin::tenants::list::<B>).post(admin::tenants::create::<B>),
        )
        .route(
            "/admin/v1/tenants/{tenant}",
            get(admin::tenants::get::<B>)
                .patch(admin::tenants::patch::<B>)
                .delete(admin::tenants::delete::<B>),
        )
        .route(
            "/admin/v1/tenants/{tenant}/quota",
            put(admin::tenants::quota::<B>),
        )
        .route(
            "/admin/v1/tenants/{tenant}/tokens",
            post(admin::tenants::token::<B>),
        )
        .route(
            "/admin/v1/tenants/{tenant}/admins",
            post(admin::admins::post::<B>),
        )
        .route(
            "/admin/v1/operator-tokens",
            get(admin::operator_tokens::list::<B>).post(admin::operator_tokens::create::<B>),
        )
        .route(
            "/admin/v1/operator-tokens/{id}",
            delete(admin::operator_tokens::revoke::<B>),
        )
        .route("/admin/v1/usage", get(admin::usage::get::<B>))
        .route(
            "/admin/v1/caches/{cache}/scrub",
            post(admin::scrub::post::<B>),
        )
        .route("/admin/v1/health", get(admin::health::get::<B>))
        .route(
            "/admin/v1/audiences/release",
            post(admin::audiences::release::<B>),
        )
}

/// The metrics listener.
pub fn metrics_router<B: Backend>(app: Arc<App<B>>) -> Router {
    wrap(
        Router::new()
            .route("/metrics", get(metrics_page::get::<B>))
            .route("/livez", get(health::live))
            .route("/readyz", get(health::ready::<B>)),
        app,
    )
}
