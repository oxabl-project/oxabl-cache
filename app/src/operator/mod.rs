//! The operator console at `/console`: the cache server's tenants with their status, limits and
//! this month's usage; one tenant, suspended or resumed, with new limits; and the server's health.
//! Nothing here exists unless `OPERATOR_CONSOLE=true` (`AppMode::operator_console`): off, each
//! path is the 404 fallback.
//!
//! It calls the server's `/admin/v1` with the app's operator token (`OXABL_OPERATOR_TOKEN`), which
//! no page, prop, log line or error carries. Who may use it:
//!
//! - **Hosted:** an account with the operator role (`users.operator_since`, set only by the
//!   deployer's `operator:grant`), a verified email and two-factor sign-in on. A write needs a
//!   re-authentication in the last ten minutes (`/confirm-password`, with the second factor), as
//!   the identity provider wizard does.
//! - **Self-hosted:** a member signed in through the member sign-in of the tenant `OPERATOR_TENANT`
//!   whose session the server reports as a tenant admin there: `GET /v1/me` with the member's own
//!   session token, on every console request. The app has no verifier of its own. A write needs a
//!   cache session signed in within the last ten minutes; otherwise the person signs in again.
//!
//! Anyone else gets 403 inside the console.

pub mod health;
pub mod overrides;
pub mod status;
pub mod stripe_health;
pub mod tenants;

use laravel::auth::{Authenticate, RequestGuard};
use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::errors::Status;
use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::inertia::props;
use laravel::prelude::*;

use crate::cache::{self, AdminClient, CacheClient, Provisioning, TenantId};
use crate::config::mode::AppMode;
use crate::hosted::accounts::recent;
use crate::hosted::accounts::two_factor::settings::SETTINGS_PATH as TWO_FACTOR_SETTINGS;
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, MemberSession, Place, SignInRequired, refused};
use crate::models::{Actor, User};

/// The console's home: the tenants.
pub const CONSOLE_PATH: &str = "/console";
/// Requests to the console from one address in a minute.
const REQUESTS_PER_MINUTE: u32 = 120;

const NOT_AN_OPERATOR: &str = "The operator console is for the service's operators. Your account is not one.";
const UNVERIFIED: &str = "An operator verifies the account's email first.";
const OTHER_TENANT: &str = "The operator console is for the administrators of the operator tenant. You are signed in to another tenant: \
     sign out, then sign in to the operator tenant.";
const NOT_AN_ADMIN: &str =
    "The operator console is for the operator tenant's administrators. The cache server does not report you as one.";
const SERVER_DOWN: &str = "The cache server did not answer, so the console cannot check who you are. Try again.";

/// The console's routes in the hosted service: the account guard comes first, so a guest logs in.
pub fn hosted_routes(route: &mut Router) {
    route
        .middleware(Authenticate)
        .middleware(throttle_console)
        .middleware(operator_only)
        .group(|route| {
            console_routes(route);
            route
                .delete("/console/tenants/{tenant}/overrides/{kind}", overrides::destroy)
                .middleware(recently_confirmed);
        });
}

/// The console's routes in a self-hosted install: a guest goes to the member sign-in of the
/// operator tenant. There is no billing, so no override to clear.
pub fn self_hosted_routes(route: &mut Router) {
    route
        .middleware(throttle_console)
        .middleware(operator_only)
        .group(console_routes);
}

fn console_routes(route: &mut Router) {
    route.get(CONSOLE_PATH, tenants::index);
    route.get("/console/tenants/{tenant}", tenants::show);
    route.get("/console/health", health::show);
    route.middleware(recently_confirmed).group(|route| {
        route.post("/console/tenants/{tenant}/status", status::store);
        route.put("/console/tenants/{tenant}/quota", status::update_quota);
    });
}

#[middleware]
pub async fn throttle_console(request: Request, next: Next) -> laravel::Result<Response> {
    let address = request.ip().to_string();

    Throttle::per_minute(REQUESTS_PER_MINUTE)
        .bucket("console")
        .by(address)
        .handle(request, next)
        .await
}

/// The operator of a console request, as the audit names them.
#[derive(Clone, Debug)]
pub struct Operator {
    pub actor: Actor,
}

impl<S: Send + Sync> FromRequestParts<S> for Operator {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(|| laravel::abort(403))
    }
}

/// Lets an operator through, and nobody else: 403 inside the console.
#[middleware]
pub async fn operator_only(mut request: Request, next: Next) -> laravel::Result<Response> {
    let mode = laravel::config().section::<AppMode>().clone();
    let operator = if mode.hosted {
        account_operator(&request).await?
    } else {
        let tenant = mode
            .operator_tenant
            .clone()
            .ok_or_else(|| laravel::abort_with(500, "OPERATOR_TENANT is not set"))?;
        member_operator(&request, &tenant).await?
    };
    request.extensions_mut().insert(operator);

    Ok(next.run(request).await)
}

async fn account_operator(request: &Request) -> laravel::Result<Operator> {
    let user: Option<User> = request.user().await?;
    let Some(user) = user else {
        return Err(laravel::abort(403));
    };
    if user.operator_since.is_none() {
        return Err(laravel::abort_with(403, NOT_AN_OPERATOR));
    }
    if !user.is_operator() {
        return Err(laravel::abort_with(403, UNVERIFIED));
    }
    if !user.has_two_factor() {
        return Err(TwoFactorRequired.into());
    }

    Ok(Operator {
        actor: Actor {
            id: Some(user.id),
            name: user.email.clone(),
        },
    })
}

/// An operator of the hosted console whose account has no two-factor sign-in: 403, with the way
/// to turn it on.
#[derive(Debug, thiserror::Error, Status)]
#[error("Set up two-factor sign-in first: the operator console needs it on your account.")]
#[status(403)]
pub struct TwoFactorRequired;

impl TwoFactorRequired {
    /// The error page with a link to the two-factor settings; JSON keeps the framework's answer.
    pub fn render(&self, request: &Request, status: StatusCode) -> Option<Response> {
        let page = request.inertia()?.render(
            "Error",
            props! {
                error => props! {
                    status => status.as_u16(),
                    message => self.to_string(),
                    link => props! {
                        href => TWO_FACTOR_SETTINGS,
                        label => "Set up two-factor sign-in",
                    },
                },
            },
        );

        Some((status, page).into_response())
    }
}

/// A member of the operator tenant whom the server reports as its admin. The check is the
/// server's own: `GET /v1/me` with the member's session token.
async fn member_operator(request: &Request, tenant: &TenantId) -> laravel::Result<Operator> {
    let session = request.session()?;
    if !Member::is_signed_in(session, &Place::Root) {
        return Err(SignInRequired::guest(&Place::Root, Some(tenant.clone())).into());
    }
    let Some(member) = MemberSession.user(request).await? else {
        return Err(SignInRequired::guest(&Place::Root, Some(tenant.clone())).into());
    };
    if member.tenant != *tenant {
        return Err(laravel::abort_with(403, OTHER_TENANT));
    }
    let client = laravel::container::resolve::<CacheClient>().await?;
    let me = match client.me(&member.token).await {
        Ok(me) => me,
        Err(cache::Error::Unauthenticated) => return Err(refused(cache::Error::Unauthenticated)),
        Err(error) => {
            tracing::warn!(%error, "the cache server did not say who the console's member is");
            return Err(laravel::abort_with(503, SERVER_DOWN));
        }
    };
    if me.tenant != *tenant || !me.tenant_admin {
        return Err(laravel::abort_with(403, NOT_AN_ADMIN));
    }

    Ok(Operator {
        actor: Actor {
            id: None,
            name: me.principal,
        },
    })
}

/// A console write needs a re-authentication in the last ten minutes; after it, the person comes
/// back to the tenant's page. Hosted, it is `/confirm-password`. Self-hosted, it is a sign-in of the
/// operator tenant: a cache session signed in within that time.
#[middleware]
pub async fn recently_confirmed(request: Request, next: Next) -> laravel::Result<Response> {
    let mode = laravel::config().section::<AppMode>().clone();
    let tenant = request.route("tenant").unwrap_or_default().to_owned();
    let back = match tenant.parse::<TenantId>() {
        Ok(tenant) => tenant_path(&tenant),
        Err(_) => CONSOLE_PATH.to_owned(),
    };
    if mode.hosted {
        let user: Option<User> = request.user().await?;
        let session = request.session()?;
        if user.is_some_and(|user| recent::is_recent(session, &user)) {
            return Ok(next.run(request).await);
        }

        return Ok(recent::ask_for_confirmation_then(&request, &back));
    }
    let operator_tenant = mode
        .operator_tenant
        .ok_or_else(|| laravel::abort_with(500, "OPERATOR_TENANT is not set"))?;
    let member = MemberSession.user(&request).await?;
    if member.is_some_and(|member| member.is_fresh()) {
        return Ok(next.run(request).await);
    }

    Ok(Member::ask_to_sign_in_again(&request, &operator_tenant, &back))
}

pub fn tenant_path(tenant: &TenantId) -> String {
    format!("/console/tenants/{tenant}")
}

/// What the console says when the server refused or failed a call that needs `scope`. It names the
/// scope, never the token.
pub fn refusal(error: &cache::Error, scope: &str) -> String {
    match error {
        cache::Error::Unauthenticated => {
            "The cache server does not accept the app's operator token (OXABL_OPERATOR_TOKEN).".to_owned()
        }
        error if error.is_forbidden() => {
            format!("The cache server refused the call: the app's operator token lacks the scope {scope}.")
        }
        error if error.is_not_found() => "The cache server has no such tenant.".to_owned(),
        cache::Error::Refused(refusal) => format!("The cache server answered {}: {}", refusal.status, refusal.message),
        cache::Error::Timeout | cache::Error::Unreachable => "The cache server did not answer. Try again.".to_owned(),
        _ => "The cache server's answer could not be read.".to_owned(),
    }
}

/// Flashes `notice` and goes back to `path`.
pub fn back(path: &str, notice: Notice) -> laravel::Result<laravel::inertia::HttpResponse> {
    laravel::inertia::flash("notice", notice)?;

    laravel::inertia::location(path)
}

/// The console's admin client, or the words that say the console is not set up.
pub fn configured(provisioning: &Provisioning) -> Result<&AdminClient, &'static str> {
    provisioning.client().ok_or(NOT_CONFIGURED)
}

pub const NOT_CONFIGURED: &str =
    "The console has no cache server to call: set CACHE_SERVER_URL and OXABL_OPERATOR_TOKEN in the app's environment.";
