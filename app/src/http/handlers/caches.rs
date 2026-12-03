//! `GET /caches`: the caches the signed-in member can see.

use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::task;
use serde::Serialize;

use crate::cache::{AdminCache, CacheClient, CacheId, CacheSummary, Error, Me};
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
