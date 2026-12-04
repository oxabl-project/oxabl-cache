//! `GET /caches/{cache}/owner/join-requests`: the pending join requests as the server lists them,
//! ID tokens included, for the owner worker that checks each one.

use laravel::prelude::*;
use laravel::routing::Params;

use crate::cache::CacheClient;
use crate::http::handlers::owner::{CacheAddress, cache_of, for_worker, relay};
use crate::http::member::Member;

pub async fn index(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(&request) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;
    let batch = match client.join_requests(&member.token, &cache).await {
        Ok(batch) => batch,
        Err(error) => return relay(error),
    };
    let body = format!("{{\"requests\":{}}}", batch.forwarded);

    Ok((
        StatusCode::OK,
        [("content-type", "application/json"), ("cache-control", "no-store")],
        body,
    )
        .into_response())
}
