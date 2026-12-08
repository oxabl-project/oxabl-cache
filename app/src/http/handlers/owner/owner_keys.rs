//! `POST /caches/{cache}/owner/owner-keys`: registers the key of an owner the browser just made,
//! so the server accepts the first roster it signs. Only a cache without a roster takes one this
//! way: once members trust a roster, its owners change the keys with the CLI. The key replaces the
//! placeholder that this browser created the cache with, which nobody holds.

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::ValidRequest;

use crate::cache::{CacheClient, OwnerKey};
use crate::http::handlers::owner::{CacheAddress, cache_of, for_worker, message, relay};
use crate::http::handlers::owner_scope::{forget_placeholder, placeholder_of};
use crate::http::member::Member;

/// The most owner keys a vault pins, and so a cache has.
const OWNER_KEYS_MAX: usize = 16;

#[laravel::input]
#[validate(anyone)]
pub struct NewOwnerKey {
    /// The owner's public signing key, as 64 lowercase hex characters.
    #[validate(required, max_length(64))]
    pub key: String,
}

pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    session: Session,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    input: ValidRequest<NewOwnerKey>,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(input.request()) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;
    let Ok(key) = input.key.parse::<OwnerKey>() else {
        return Ok(message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "An owner key is 64 lowercase hex characters.",
        ));
    };
    let info = match client.cache(&member.token, &cache).await {
        Ok(info) => info,
        Err(error) => return relay(error),
    };
    if info.roster_version != 0 {
        return Ok(message(
            StatusCode::CONFLICT,
            "This cache has a roster already. Its owners add an owner key with the CLI.",
        ));
    }
    let mut keys = match client.owner_keys(&member.token, &cache).await {
        Ok(keys) => keys,
        Err(error) => return relay(error),
    };
    if keys.contains(&key) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let placeholder = placeholder_of(&session, &cache);
    keys.retain(|held| Some(held) != placeholder.as_ref());
    if keys.len() >= OWNER_KEYS_MAX {
        return Ok(message(
            StatusCode::CONFLICT,
            "This cache has 16 owner keys, the most it may have.",
        ));
    }
    keys.push(key);

    match client.put_owner_keys(&member.token, &cache, &keys).await {
        Ok(()) => {
            forget_placeholder(&session, &cache);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Err(error) => relay(error),
    }
}
