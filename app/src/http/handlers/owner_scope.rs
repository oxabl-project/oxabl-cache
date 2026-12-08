//! `POST /caches/{cache}/owner-scope`: a tenant admin takes the owner's scopes on a cache that has
//! no roster yet, so that they can make its first owner, and signs in again to hold them. The
//! caches page offers it, since a cache's own page needs a scope on the cache. The cache creation
//! ends the same way.

use laravel::inertia;
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{InvalidInput, ValidRequest, invalid};
use serde_json::json;

use crate::cache::{CacheClient, CacheId, Error, Me, OwnerKey};
use crate::http::handlers::owner::{CacheAddress, cache_of};
use crate::http::handlers::sign_in_settings::Notice;
use crate::http::member::{Member, Place, refused};

/// What the person who makes the first owner holds on the cache: an owner's token scopes, and
/// `write:personal` so that their own computer may write once it joins.
pub const OWNER_SCOPES: [&str; 3] = ["read", "write:personal", "cache:admin"];

/// The reason the sign-in page shows after the admin took the owner's scopes; the page says it only
/// when the session holds it.
pub const OWNER_SCOPE_REASON: &str = "owner_scope";

/// The session key of the placeholder owner keys of the caches this browser created, by cache id.
const PLACEHOLDERS: &str = "placeholder_owner_keys";

#[laravel::input]
#[validate(anyone)]
pub struct TakeScopes {
    /// The admin read that the cache already holds owner keys, and takes the owner's scopes anyway.
    pub confirm_foreign_keys: Option<bool>,
}

pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    input: ValidRequest<TakeScopes>,
) -> laravel::Result<Response> {
    let cache = cache_of(&address)?;
    let me = client.me(&member.token).await.map_err(refused)?;
    if !me.tenant_admin {
        return Err(laravel::abort(403));
    }
    // `me` lists every cache of the tenant for a tenant admin, also one it holds no scope on,
    // which `GET /v1/caches/{cache}` refuses.
    let Some(listed) = me.caches.iter().find(|listed| listed.id == cache) else {
        return Err(laravel::abort(404));
    };
    if listed.roster_version != 0 {
        return Err(laravel::abort(409));
    }

    // A cache made on the command line holds its owner's key from the start, with no roster until
    // the owner publishes it. Taking the scopes then needs the admin's word, checked here.
    let held = client.owner_keys(&member.token, &cache).await.map_err(refused_keys)?;
    let own = placeholder_of(&session, &cache);
    let foreign = held.iter().filter(|key| Some(*key) != own.as_ref()).count();
    if foreign > 0 && input.confirm_foreign_keys != Some(true) {
        invalid!(confirm => format!(
            "This cache has {foreign} owner key{} but no roster. Its owner may be publishing it from the command line, \
             and your first owner would take that owner's place. Take the owner's scopes only if you mean to.",
            if foreign == 1 { "" } else { "s" },
        ));
    }

    // The grant replaces the principal's scopes on the cache, so the ones it holds stay in it.
    let standing = client.grants(&member.token).await.map_err(refused_grants)?;
    let mut scopes: Vec<String> = OWNER_SCOPES.iter().map(|scope| (*scope).to_owned()).collect();
    for scope in standing
        .iter()
        .filter(|grant| grant.principal == me.principal && grant.cache.as_ref() == Some(&cache))
        .flat_map(|grant| &grant.scopes)
    {
        if !scopes.contains(scope) {
            scopes.push(scope.clone());
        }
    }

    let taking = Taking {
        cache: &cache,
        scopes: &scopes,
        name: Created::No(&listed.display_name),
        answer: Answer::of(input.request()),
    };

    take_owner_scope(&client, &member, &session, &me, taking).await
}

fn invalid_error(field: &str, message: String) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add(field, message);

    errors.into()
}

fn refused_keys(error: Error) -> laravel::Error {
    match error {
        Error::Unauthenticated => refused(error),
        error => invalid_error(
            "owner_keys",
            format!("The cache's owner keys could not be read: {error}."),
        ),
    }
}

fn refused_grants(error: Error) -> laravel::Error {
    match error {
        Error::Unauthenticated => refused(error),
        error => invalid_error(
            "owner_scope",
            format!("Your standing scopes could not be read: {error}."),
        ),
    }
}

/// Whether the caches page that the admin comes back to names a cache the admin just made.
pub enum Created<'a> {
    Yes(&'a str),
    No(&'a str),
}

/// How the browser reads the answer: an Inertia visit follows a location header, a plain JSON
/// request reads `location` from the body, and anything else gets a redirect.
#[derive(Clone, Copy)]
pub enum Answer {
    Inertia,
    Json,
}

impl Answer {
    pub fn of(request: &Request) -> Self {
        if request.header("x-inertia").is_none() && request.wants_json() {
            Self::Json
        } else {
            Self::Inertia
        }
    }

    fn to(self, location: String) -> laravel::Result<Response> {
        match self {
            Self::Inertia => Ok(Response::new(inertia::location(location)?)),
            Self::Json => Ok(Json(json!({ "location": location })).into_response()),
        }
    }
}

/// What `take_owner_scope` grants and how it answers.
pub struct Taking<'a> {
    pub cache: &'a CacheId,
    pub scopes: &'a [String],
    pub name: Created<'a>,
    pub answer: Answer,
}

/// Grants the member `scopes` on `cache` and sends them to sign in again, back to the cache's
/// page. When the grant fails, the caches page says so and offers it again.
pub async fn take_owner_scope(
    client: &CacheClient,
    member: &Member,
    session: &Session,
    me: &Me,
    taking: Taking<'_>,
) -> laravel::Result<Response> {
    let Taking {
        cache,
        scopes,
        name,
        answer,
    } = taking;
    let page = format!("/caches/{cache}");
    let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();
    match client.put_grant(&member.token, &me.principal, cache, &scopes).await {
        Ok(()) => {}
        Err(error @ Error::Unauthenticated) => return Err(refused(error)),
        Err(error) => {
            tracing::warn!(%error, %cache, "the owner's scopes could not be granted");
            let message = match name {
                Created::Yes(name) => format!(
                    "The cache {name} is created, but the owner's scopes on it could not be granted ({error}). \
                     Use \"Take the owner's scopes\" on its row."
                ),
                Created::No(name) => format!("The owner's scopes on {name} could not be granted ({error}). Try again."),
            };
            inertia::flash("notice", Notice::error(message))?;

            return answer.to(member.place.path("/caches"));
        }
    }
    Member::return_after_sign_in(session, &member.place, &page);
    Member::explain_sign_in(session, OWNER_SCOPE_REASON);

    answer.to(sign_in_again(member))
}

/// The sign-in page, saying why. At the root it names the tenant the session's address named.
fn sign_in_again(member: &Member) -> String {
    let page = member.place.path("/sign-in?reason=owner_scope");
    match (&member.place, &member.tenant_in_address) {
        (Place::Root, Some(tenant)) => format!("{page}&tenant={tenant}"),
        _ => page,
    }
}

/// Keeps the placeholder key a new cache was created with, so the first owner's key replaces it.
pub fn remember_placeholder(session: &Session, cache: &CacheId, key: &OwnerKey) {
    session.put(&format!("{PLACEHOLDERS}.{cache}"), key.to_hex());
}

/// The placeholder key `cache` was created with in this browser, if any.
pub fn placeholder_of(session: &Session, cache: &CacheId) -> Option<OwnerKey> {
    session
        .get::<String>(&format!("{PLACEHOLDERS}.{cache}"))
        .and_then(|hex| hex.parse().ok())
}

pub fn forget_placeholder(session: &Session, cache: &CacheId) {
    session.forget(&format!("{PLACEHOLDERS}.{cache}"));
}
