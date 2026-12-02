//! The member's cache session: the server's session token and its tenant, kept in the app's
//! encrypted session. It is a request guard of its own, because the application's one session
//! guard belongs to accounts in hosted mode.

use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::errors::Status;
use laravel::hash::PasswordHash;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cache::{self, SessionToken, TenantId};

/// The session key of the member's cache session.
pub const MEMBER: &str = "member";

/// A signed-in member: the token the server issued and the tenant it belongs to.
#[derive(Clone)]
pub struct Member {
    pub token: SessionToken,
    pub tenant: TenantId,
    /// The tenant as the sign-in address named it; `None` on a single-tenant server.
    pub tenant_in_address: Option<TenantId>,
}

impl Authenticatable for Member {
    type Id = String;

    fn auth_id(&self) -> String {
        self.tenant.to_string()
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// What the session holds. The token is written only here, never into a page or a log.
#[derive(Serialize, Deserialize)]
struct Stored {
    token: String,
    tenant: TenantId,
    tenant_in_address: Option<TenantId>,
    /// Unix seconds, as the server stated it.
    expires_at: i64,
}

impl Member {
    /// Keeps a new cache session, under a new session id.
    pub fn start(
        session: &Session,
        session_token: &SessionToken,
        tenant: TenantId,
        tenant_in_address: Option<TenantId>,
        expires_at: i64,
    ) -> laravel::Result<()> {
        session.regenerate()?;
        session.regenerate_token()?;
        session.put(
            MEMBER,
            Stored {
                token: session_token.expose().to_owned(),
                tenant,
                tenant_in_address,
                expires_at,
            },
        );

        Ok(())
    }

    /// Whether the session holds a cache session, expired or not.
    pub fn is_signed_in(session: &Session) -> bool {
        session.has(MEMBER)
    }

    /// The tenant to name again on the sign-in page: the one the sign-in address carried.
    fn tenant_of(session: &Session) -> Option<TenantId> {
        session
            .get::<Stored>(MEMBER)
            .and_then(|stored| stored.tenant_in_address)
    }
}

/// Reads the member from the session. A guest, and a member whose session has passed its expiry,
/// go to the sign-in page; the expired one loses the token without a call to the server.
#[singleton]
pub struct MemberSession;

impl RequestGuard for MemberSession {
    type User = Member;

    async fn user(&self, request: &Request) -> laravel::Result<Option<Member>> {
        let session = request.session()?;
        let Some(stored) = session.get::<Stored>(MEMBER) else {
            return Err(SignInRequired::guest(tenant_in_query(request)).into());
        };
        if stored.expires_at <= laravel::now().timestamp().as_second() {
            session.forget(MEMBER);
            return Err(SignInRequired::expired(stored.tenant_in_address).into());
        }

        Ok(Some(Member {
            token: SessionToken::new(stored.token),
            tenant: stored.tenant,
            tenant_in_address: stored.tenant_in_address,
        }))
    }
}

/// The `tenant` of the address, when it is a tenant id.
pub fn tenant_in_query(request: &Request) -> Option<TenantId> {
    request
        .uri()
        .query()?
        .split('&')
        .find_map(|pair| pair.strip_prefix("tenant="))
        .and_then(|text| text.parse().ok())
}

/// The request needs a cache session it does not have. A browser goes to the sign-in page, as a
/// full page load so the page's policy follows; a JSON caller gets 401.
#[derive(Debug, thiserror::Error, Status)]
#[error("sign in to continue")]
#[status(401)]
pub struct SignInRequired {
    tenant: Option<TenantId>,
    expired: bool,
}

impl SignInRequired {
    pub fn guest(tenant: Option<TenantId>) -> Self {
        Self { tenant, expired: false }
    }

    pub fn expired(tenant: Option<TenantId>) -> Self {
        Self { tenant, expired: true }
    }

    /// The sign-in page's address for this refusal.
    pub fn location(&self) -> String {
        let mut query = Vec::new();
        if let Some(tenant) = &self.tenant {
            query.push(format!("tenant={tenant}"));
        }
        if self.expired {
            query.push("reason=expired".to_owned());
        }

        if query.is_empty() {
            "/sign-in".to_owned()
        } else {
            format!("/sign-in?{}", query.join("&"))
        }
    }

    pub fn render(&self, request: &Request) -> Response {
        if request.wants_json() {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "message": self.to_string() })),
            )
                .into_response();
        }
        match request.inertia() {
            Some(inertia) => Response::new(inertia.location(self.location())),
            None => Response::new(Redirect::to(self.location())),
        }
    }
}

/// The server answered 401 to a call with the member's token: an expected end of a session, not a
/// failure of the app.
#[derive(Debug, thiserror::Error, Status)]
#[error("the cache server no longer accepts this session")]
#[status(401)]
pub struct SessionRefused;

/// A failed call to the cache server as a handler returns it: a 401 ends the member's session.
pub fn refused(error: cache::Error) -> laravel::Error {
    match error {
        cache::Error::Unauthenticated => SessionRefused.into(),
        other => other.into(),
    }
}

/// The server no longer accepts the member's session: the app forgets it, whatever the call was.
pub fn drop_refused_session(request: &Request) -> SignInRequired {
    let tenant = request.session().ok().and_then(|session| {
        let tenant = Member::tenant_of(session);
        session.forget(MEMBER);
        tenant
    });

    SignInRequired::expired(tenant)
}

/// The renderer for errors of the cache client: a 401 drops the member's session, also from a
/// handler that did not pass it through [`refused`].
pub fn render_cache_error(error: &cache::Error, request: &Request) -> Option<Response> {
    matches!(error, cache::Error::Unauthenticated).then(|| drop_refused_session(request).render(request))
}
