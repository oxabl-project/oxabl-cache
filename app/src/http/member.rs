//! The member's cache session: the server's session token and its tenant, kept in the app's
//! encrypted session. It is a request guard of its own, because the application's one session
//! guard belongs to accounts in hosted mode.
//!
//! Self-hosted, the member's pages are at the app's root and the session holds one cache session.
//! In the hosted service they are under `/orgs/{org}`, each organization has its own cache session
//! in the person's session, and the tenant is always the organization's, never the request's.

use std::collections::BTreeMap;

use laravel::auth::{Authenticatable, RequestGuard};
use laravel::axum::extract::FromRequestParts;
use laravel::axum::http::request::Parts;
use laravel::container::singleton;
use laravel::errors::Status;
use laravel::hash::PasswordHash;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cache::{self, Grant, SessionToken, TenantId};
use crate::config::mode::AppMode;
use crate::hosted::accounts::recent::RECENT_SECONDS;

/// The session key of the member's cache session, self-hosted.
pub const MEMBER: &str = "member";
const RETURN_TO: &str = "member_sign_in_return_to";
const SIGN_IN_REASON: &str = "member_sign_in_reason";
/// The session key of the organizations' cache sessions in the hosted service, by public id.
pub const ORG_MEMBERS: &str = "org_members";
const TENANT_ADMIN: &str = "tenant:admin";

/// Where a member's pages are, and so which cache session and tenant they use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Self-hosted: the pages at the app's root, and the tenant the address names.
    Root,
    /// The hosted service: the pages of one organization, and its tenant.
    Organization(OrgPlace),
}

/// The organization of an `/orgs/{org}` request, which its route middleware found for a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgPlace {
    pub public_id: String,
    /// `None` until the organization's tenant is provisioned.
    pub tenant: Option<TenantId>,
}

impl Place {
    /// The place of a request: the organization its route middleware found, or the root.
    pub fn of(request: &Request) -> Self {
        request
            .extension::<OrgPlace>()
            .cloned()
            .map_or(Self::Root, Self::Organization)
    }

    /// The place an address names, for code that runs without the route's middleware, such as an
    /// error's renderer. It knows the organization's id, not its tenant.
    pub fn in_address(request: &Request) -> Self {
        if let Some(org) = request.extension::<OrgPlace>() {
            return Self::Organization(org.clone());
        }
        if !laravel::config().section::<AppMode>().hosted {
            return Self::Root;
        }
        let public_id = request
            .uri()
            .path()
            .strip_prefix("/orgs/")
            .and_then(|rest| rest.split('/').next())
            .filter(|id| crate::models::Organization::is_public_id(id));

        public_id.map_or(Self::Root, |public_id| {
            Self::Organization(OrgPlace {
                public_id: public_id.to_owned(),
                tenant: None,
            })
        })
    }

    /// `path` among this place's pages: `/caches` or `/orgs/{org}/caches`.
    pub fn path(&self, path: &str) -> String {
        match self {
            Self::Root => path.to_owned(),
            Self::Organization(org) => format!("/orgs/{}{path}", org.public_id),
        }
    }

    /// The organization's public id, or `None` at the root.
    pub fn organization(&self) -> Option<&str> {
        match self {
            Self::Root => None,
            Self::Organization(org) => Some(&org.public_id),
        }
    }

    fn session_key(&self) -> String {
        match self {
            Self::Root => MEMBER.to_owned(),
            Self::Organization(org) => format!("{ORG_MEMBERS}.{}", org.public_id),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Place {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<OrgPlace>()
            .cloned()
            .map_or(Self::Root, Self::Organization))
    }
}

/// A signed-in member: the token the server issued and the tenant it belongs to.
#[derive(Clone)]
pub struct Member {
    pub token: SessionToken,
    pub tenant: TenantId,
    /// The tenant to name to the server; `None` on a single-tenant server. In the hosted service
    /// it is the organization's tenant.
    pub tenant_in_address: Option<TenantId>,
    pub place: Place,
    /// Unix seconds of the sign-in that made the session; 0 for a session made before it was kept.
    pub signed_in_at: i64,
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
    /// Unix seconds of the sign-in.
    #[serde(default)]
    signed_in_at: i64,
    /// Whether the session's grants hold `tenant:admin`, for the links to the tenant's pages. The
    /// server decides every call; this only picks what the navigation offers.
    #[serde(default)]
    tenant_admin: bool,
}

impl Member {
    /// Keeps a new cache session for `place`, under a new session id.
    pub fn start(
        session: &Session,
        place: &Place,
        session_token: &SessionToken,
        tenant: TenantId,
        tenant_in_address: Option<TenantId>,
        expires_at: i64,
        grants: &[Grant],
    ) -> laravel::Result<()> {
        session.regenerate()?;
        session.regenerate_token()?;
        session.put(
            &place.session_key(),
            Stored {
                token: session_token.expose().to_owned(),
                tenant,
                tenant_in_address,
                expires_at,
                signed_in_at: laravel::now().timestamp().as_second(),
                tenant_admin: grants
                    .iter()
                    .any(|grant| grant.cache.is_none() && grant.scopes.iter().any(|scope| scope == TENANT_ADMIN)),
            },
        );

        Ok(())
    }

    /// Whether the person signed in within the last ten minutes: the window of a hosted
    /// re-authentication. A session of unknown age is not fresh.
    pub fn is_fresh(&self) -> bool {
        self.signed_in_at > 0 && laravel::now().timestamp().as_second() - self.signed_in_at < RECENT_SECONDS
    }

    /// Sends the person to the sign-in of `tenant` to sign in again, and after it to `return_to`.
    pub fn ask_to_sign_in_again(request: &Request, tenant: &TenantId, return_to: &str) -> Response {
        if let Ok(session) = request.session() {
            session.put(RETURN_TO, return_to.to_owned());
        }

        Redirect::to(format!("/sign-in?tenant={tenant}&reason=reauthenticate")).into_response()
    }

    /// Where the next sign-in of `place` goes instead of the caches: one of its own pages.
    pub fn return_after_sign_in(session: &Session, place: &Place, path: &str) {
        session.put(RETURN_TO, place.path(path));
    }

    /// Remembers why the next sign-in page is shown, for a reason that states something about the
    /// session: the page may not take it from the address.
    pub fn explain_sign_in(session: &Session, reason: &str) {
        session.put(SIGN_IN_REASON, reason.to_owned());
    }

    /// The reason [`Self::explain_sign_in`] kept, until a sign-in finishes.
    pub fn sign_in_explained_by(session: &Session) -> Option<String> {
        session.get(SIGN_IN_REASON)
    }

    /// Where a finished sign-in of `place` goes: the page that asked to sign in again, else
    /// `default`. An organization's sign-in goes only to one of that organization's pages.
    pub fn take_return_to(session: &Session, place: &Place, default: String) -> String {
        let own = place.path("/");
        session.forget(SIGN_IN_REASON);
        session
            .pull::<String>(RETURN_TO)
            .filter(|path| path.starts_with(&own) && !path.starts_with("//"))
            .unwrap_or(default)
    }

    /// Whether the cache session of `place` was opened with `tenant:admin`.
    pub fn holds_tenant_admin(session: &Session, place: &Place) -> bool {
        session
            .get::<Stored>(&place.session_key())
            .is_some_and(|stored| stored.tenant_admin)
    }

    /// Whether the session holds a cache session for `place`, expired or not.
    pub fn is_signed_in(session: &Session, place: &Place) -> bool {
        session.has(&place.session_key())
    }

    /// Forgets the cache session of `place` and nothing else.
    pub fn forget(session: &Session, place: &Place) {
        session.forget(&place.session_key());
    }

    /// Every cache session token the session holds, of every place, for a log-out to revoke.
    pub fn every_token(session: &Session) -> Vec<SessionToken> {
        let root = session.get::<Stored>(MEMBER);
        let organizations = session.get::<BTreeMap<String, Stored>>(ORG_MEMBERS).unwrap_or_default();

        root.into_iter()
            .chain(organizations.into_values())
            .map(|stored| SessionToken::new(stored.token))
            .collect()
    }

    /// The tenant to name again on the sign-in page: the one the sign-in address carried.
    fn tenant_of(session: &Session, place: &Place) -> Option<TenantId> {
        session
            .get::<Stored>(&place.session_key())
            .and_then(|stored| stored.tenant_in_address)
    }
}

/// Reads the member from the session. A guest, and a member whose session has passed its expiry,
/// go to the sign-in page; the expired one loses the token without a call to the server. In the
/// hosted service a cache session for a tenant that is no longer the organization's is dropped.
#[singleton]
pub struct MemberSession;

impl RequestGuard for MemberSession {
    type User = Member;

    async fn user(&self, request: &Request) -> laravel::Result<Option<Member>> {
        let place = Place::of(request);
        let session = request.session()?;
        let key = place.session_key();
        let Some(stored) = session.get::<Stored>(&key) else {
            let tenant = match place {
                Place::Root => tenant_in_query(request),
                Place::Organization(_) => None,
            };
            return Err(SignInRequired::guest(&place, tenant).into());
        };
        if let Place::Organization(org) = &place
            && org.tenant.as_ref() != Some(&stored.tenant)
        {
            session.forget(&key);
            return Err(SignInRequired::guest(&place, None).into());
        }
        if stored.expires_at <= laravel::now().timestamp().as_second() {
            session.forget(&key);
            return Err(SignInRequired::expired(&place, stored.tenant_in_address).into());
        }

        Ok(Some(Member {
            token: SessionToken::new(stored.token),
            tenant: stored.tenant,
            tenant_in_address: stored.tenant_in_address,
            place,
            signed_in_at: stored.signed_in_at,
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
    sign_in: String,
    tenant: Option<TenantId>,
    expired: bool,
}

impl SignInRequired {
    /// The tenant goes into the address at the root only: an organization's sign-in names none.
    pub fn guest(place: &Place, tenant: Option<TenantId>) -> Self {
        Self::new(place, tenant, false)
    }

    pub fn expired(place: &Place, tenant: Option<TenantId>) -> Self {
        Self::new(place, tenant, true)
    }

    fn new(place: &Place, tenant: Option<TenantId>, expired: bool) -> Self {
        Self {
            sign_in: place.path("/sign-in"),
            tenant: tenant.filter(|_| *place == Place::Root),
            expired,
        }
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
            self.sign_in.clone()
        } else {
            format!("{}?{}", self.sign_in, query.join("&"))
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
/// Only the cache session of the address's place goes.
pub fn drop_refused_session(request: &Request) -> SignInRequired {
    let place = Place::in_address(request);
    let tenant = request.session().ok().and_then(|session| {
        let tenant = Member::tenant_of(session, &place);
        Member::forget(session, &place);
        tenant
    });

    SignInRequired::expired(&place, tenant)
}

/// The renderer for errors of the cache client: a 401 drops the member's session, also from a
/// handler that did not pass it through [`refused`].
pub fn render_cache_error(error: &cache::Error, request: &Request) -> Option<Response> {
    matches!(error, cache::Error::Unauthenticated).then(|| drop_refused_session(request).render(request))
}
