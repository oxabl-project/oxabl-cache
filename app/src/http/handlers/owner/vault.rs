//! `GET, PUT /caches/{cache}/owner/vault`: the member's own sealed owner vault. Neither the app
//! nor the server can open it; the worker opens it with the passphrase.

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::ValidRequest;
use serde_json::json;

use crate::cache::{CacheClient, VAULT_BYTES_MAX};
use crate::http::handlers::owner::{CacheAddress, base64, bytes_of, cache_of, for_worker, message, relay};
use crate::http::member::Member;

#[laravel::input]
#[validate(anyone)]
pub struct NextVault {
    /// The stored version plus one, or 1 for the first vault.
    #[validate(required, min_value(1))]
    pub version: u64,
    /// The sealed vault, in padded base64.
    #[validate(required, max_length(90_000))]
    pub vault: String,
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

    match client.vault(&member.token, &cache).await {
        Ok(vault) => Ok(Json(json!({
            "version": vault.version,
            "vault": base64(&vault.sealed),
            "updated_at": vault.updated_at,
        }))
        .into_response()),
        Err(error) => relay(error),
    }
}

pub async fn update(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(CacheAddress { cache: address }): Params<CacheAddress>,
    input: ValidRequest<NextVault>,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(input.request()) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;
    let Some(sealed) = bytes_of(&input.vault, VAULT_BYTES_MAX) else {
        return Ok(message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The vault is 1 byte to 64 KiB, in padded base64.",
        ));
    };

    match client.put_vault(&member.token, &cache, input.version, &sealed).await {
        Ok(written) => {
            Ok(Json(json!({ "version": written.version, "updated_at": written.updated_at })).into_response())
        }
        Err(error) => relay(error),
    }
}
