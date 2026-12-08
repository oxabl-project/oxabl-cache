//! `POST /caches/{cache}/owner-scope`: a tenant admin takes the owner's scopes on a cache that has
//! no roster yet, so that they can make its first owner, and signs in again to hold them. The
//! caches page offers it, since a cache's own page needs a scope on the cache. The cache creation
//! ends the same way.

use laravel::inertia;
use laravel::prelude::*;
use laravel::routing::Params;

use crate::cache::{CacheClient, CacheId, Error, Me, OwnerKey};
use crate::http::handlers::owner::{CacheAddress, cache_of};
use crate::http::member::{Member, Place, refused};

/// What the person who makes the first owner holds on the cache: an owner's token scopes, and
/// `write:personal` so that their own computer may write once it joins.
pub const OWNER_SCOPES: [&str; 3] = ["read", "write:personal", "cache:admin"];

/// The session key of the placeholder owner keys of the caches this browser created, by cache id.
const PLACEHOLDERS: &str = "placeholder_owner_keys";

pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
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

    take_owner_scope(&client, &member, &session, &me, &cache).await
}

/// Grants the member [`OWNER_SCOPES`] on `cache` and sends them to sign in again, back to the
/// cache's page. When the grant fails, the caches page offers it again.
pub async fn take_owner_scope(
    client: &CacheClient,
    member: &Member,
    session: &Session,
    me: &Me,
    cache: &CacheId,
) -> laravel::Result<Response> {
    let page = format!("/caches/{cache}");
    match client
        .put_grant(&member.token, &me.principal, cache, &OWNER_SCOPES)
        .await
    {
        Ok(()) => {}
        Err(error @ Error::Unauthenticated) => return Err(refused(error)),
        Err(error) => {
            tracing::warn!(%error, %cache, "the owner's scopes could not be granted");
            return Ok(Response::new(inertia::location(member.place.path("/caches"))?));
        }
    }
    Member::return_after_sign_in(session, &member.place, &page);

    Ok(Response::new(inertia::location(sign_in_again(member))?))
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
