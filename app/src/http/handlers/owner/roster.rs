//! `GET, PUT /caches/{cache}/owner/roster`: the signed roster, read and published under
//! `If-Match: "v<n>"`. The worker checks the roster against the vault's pins; the app only carries
//! it.

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::ValidRequest;
use serde_json::json;

use crate::cache::{CacheClient, ROSTER_BYTES_MAX};
use crate::http::handlers::owner::{CacheAddress, base64, bytes_of, cache_of, for_worker, message, relay};
use crate::http::member::Member;

#[laravel::input]
#[validate(anyone)]
pub struct NextRoster {
    /// The signed roster, in padded base64.
    #[validate(required, max_length(1_400_000))]
    pub roster: String,
}

pub async fn show(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(&request) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;

    match client.roster(&member.token, &cache).await {
        Ok(roster) => Ok(Json(json!({ "version": roster.version, "roster": base64(&roster.bytes) })).into_response()),
        Err(error) => relay(error),
    }
}

pub async fn update(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    input: ValidRequest<NextRoster>,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(input.request()) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;
    let Some(current) = if_match(input.request()) else {
        return Ok(message(
            StatusCode::PRECONDITION_REQUIRED,
            "A roster is published with If-Match: \"v<the version it replaces>\".",
        ));
    };
    let Some(roster) = bytes_of(&input.roster, ROSTER_BYTES_MAX) else {
        return Ok(message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The roster is 1 byte to 1 MiB, in padded base64.",
        ));
    };

    match client.put_roster(&member.token, &cache, current, &roster).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(error) => relay(error),
    }
}

/// The version `If-Match: "v<n>"` names.
fn if_match(request: &Request) -> Option<u64> {
    request
        .header("if-match")?
        .strip_prefix("\"v")?
        .strip_suffix('"')?
        .parse()
        .ok()
}
