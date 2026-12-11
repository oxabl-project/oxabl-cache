//! `GET /caches`: the caches the signed-in member can see. `POST /caches`: a tenant admin creates
//! one.

use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::task;
use laravel::validation::{ValidRequest, invalid};
use serde::Serialize;

use crate::cache::{AdminCache, CacheClient, CacheId, CacheSummary, Error, Me, OwnerKey};
use crate::config::mode::AppMode;
use crate::http::handlers::owner_scope::{
    Answer, Created, OWNER_SCOPES, Taking, remember_placeholder, take_owner_scope,
};
use crate::http::member::{Member, refused};

/// Most caches whose pending join requests the list counts; the rest show no count.
pub const PENDING_COUNTS_MAX: usize = 32;

/// One panel of a page: what the server answered, or why it could not.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Panel<T> {
    Ready { value: T },
    Failed { message: String },
}

impl<T> Panel<T> {
    pub fn from_result(result: Result<T, Error>) -> Result<Self, Error> {
        match result {
            Ok(value) => Ok(Self::Ready { value }),
            Err(Error::Unauthenticated) => Err(Error::Unauthenticated),
            Err(error) => Ok(Self::Failed {
                message: error.to_string(),
            }),
        }
    }
}

#[derive(Serialize)]
pub struct CacheList {
    tenant: String,
    /// The address people's clients reach, for the commands the page shows; `None` when the
    /// app has none configured.
    server: Option<String>,
    tenant_admin: bool,
    caches: Vec<CacheSummary>,
}

/// The list, its admin columns and its pending counts are fetched together and rendered once, so
/// nothing on the page moves after the first paint. A 401 from any call ends the session.
pub async fn index(Authenticated(member): Authenticated<Member>, client: Inject<CacheClient>) -> laravel::Result<Page> {
    let me = match client.me(&member.token).await {
        Ok(me) => me,
        Err(error) => {
            let list = Panel::<CacheList>::from_result(Err(error)).map_err(refused)?;
            return Ok(render(list, None, BTreeMap::new()));
        }
    };

    let (admin, pending) = task::join!(
        admin_caches(&client, &member, &me),
        pending_counts(&client, &member, &me)
    );
    let (admin, pending) = (admin.map_err(refused)?, pending.map_err(refused)?);
    let list = CacheList {
        tenant: me.tenant.to_string(),
        server: laravel::config()
            .section::<AppMode>()
            .cache_server_public_url
            .as_ref()
            .map(|url| url.origin().to_owned()),
        tenant_admin: me.tenant_admin,
        caches: me.caches,
    };

    Ok(render(Panel::Ready { value: list }, admin, pending))
}

fn render(
    list: Panel<CacheList>,
    admin: Option<Panel<BTreeMap<CacheId, AdminCache>>>,
    pending: BTreeMap<CacheId, usize>,
) -> Page {
    inertia::render("Caches", props! { list => list, admin => admin, pending => pending })
}

/// The tenant's own view of its caches, for a tenant admin.
async fn admin_caches(
    client: &CacheClient,
    member: &Member,
    me: &Me,
) -> Result<Option<Panel<BTreeMap<CacheId, AdminCache>>>, Error> {
    if !me.tenant_admin {
        return Ok(None);
    }
    let caches = client
        .tenant_caches(&member.token)
        .await
        .map(|caches| caches.into_iter().map(|cache| (cache.id.clone(), cache)).collect());

    Panel::from_result(caches).map(Some)
}

/// Pending join requests of the caches the member owns, at most [`PENDING_COUNTS_MAX`] calls at
/// once. A count that failed is left out.
async fn pending_counts(client: &CacheClient, member: &Member, me: &Me) -> Result<BTreeMap<CacheId, usize>, Error> {
    let owned: Vec<&CacheSummary> = me
        .caches
        .iter()
        .filter(|cache| cache.scopes.iter().any(|scope| scope == "cache:admin"))
        .take(PENDING_COUNTS_MAX)
        .collect();
    let counted = task::map(owned, PENDING_COUNTS_MAX, async |cache| {
        match client.join_requests(&member.token, &cache.id).await {
            Ok(batch) => Ok(Some((cache.id.clone(), batch.requests.len()))),
            Err(Error::Unauthenticated) => Err(Error::Unauthenticated),
            Err(error) => {
                tracing::warn!(%error, cache = %cache.id, "a pending join request count failed");
                Ok(None)
            }
        }
    })
    .await?;

    Ok(counted.into_iter().flatten().collect())
}

/// The most characters of a cache's display name the form takes. The server asks only for one.
pub const DISPLAY_NAME_CHARS_MAX: usize = 64;

#[laravel::input]
#[validate(anyone)]
pub struct NewCache {
    #[validate(required, max_length(256))]
    pub display_name: String,
    /// A public key that the browser made and dropped at once, as 64 lowercase hex characters. The
    /// server takes no cache without an owner key, and the cache's owner key can only be made once
    /// the cache has an id; the first owner replaces this one (`owner_scope`).
    #[validate(required, max_length(64))]
    pub owner_key: String,
}

/// Creates the cache, gives the member the owner's scopes on it, and sends them to sign in again:
/// a session keeps the grants it was opened with. After the sign-in, the cache's page makes its
/// first owner. A cache without a roster can always get an owner from a tenant admin, so no step
/// that fails here leaves a cache that nobody can own.
pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    input: ValidRequest<NewCache>,
) -> laravel::Result<Response> {
    let name = input.display_name.trim();
    if name.is_empty() || name.chars().count() > DISPLAY_NAME_CHARS_MAX || name.chars().any(char::is_control) {
        invalid!(display_name => "The name is 1 to 64 printable characters.");
    }
    let Ok(key) = input.owner_key.parse::<OwnerKey>() else {
        invalid!(display_name => "The browser did not send an owner key. Reload the page and try again.");
    };
    let me = client.me(&member.token).await.map_err(refused)?;
    if !me.tenant_admin {
        return Err(laravel::abort(403));
    }
    let cache = match client.create_cache(&member.token, name, &key).await {
        Ok(cache) => cache,
        Err(error) if error.is_conflict("exists") => {
            invalid!(display_name => "The tenant has a cache of this name. Pick another name.");
        }
        Err(error @ Error::Unauthenticated) => return Err(refused(error)),
        Err(error) => {
            tracing::warn!(%error, "a cache could not be created");
            invalid!(display_name => create_failure(&error));
        }
    };
    remember_placeholder(&session, &cache, &key);
    let scopes: Vec<String> = OWNER_SCOPES.iter().map(|scope| (*scope).to_owned()).collect();

    let taking = Taking {
        cache: &cache,
        scopes: &scopes,
        name: Created::Yes(name),
        answer: Answer::of(input.request()),
    };

    take_owner_scope(&client, &member, &session, &me, taking).await
}

/// What the form says when the server gave no cache. The server commits a cache before it answers,
/// so after a lost answer, a 5xx or an answer of the wrong shape the cache may exist.
fn create_failure(error: &Error) -> String {
    let unconfirmed = match error {
        Error::Timeout | Error::TooLarge(_) | Error::Malformed(_) => true,
        Error::Refused(refusal) => refusal.status >= 500,
        _ => false,
    };
    match error {
        _ if unconfirmed => "The cache server did not confirm the new cache. Reload the caches page: if it is listed, \
                             take the owner's scopes on its row."
            .to_owned(),
        Error::Refused(refusal) => format!("The cache server refused it: {}.", refusal.message),
        error => format!("The cache was not created: {error}."),
    }
}
