//! `POST /caches/{cache}/owner/join-requests/{id}/state`: the owner's decision on one request,
//! after the worker checked it and published the roster.

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::ValidRequest;

use crate::cache::{CacheClient, JoinDecision, JoinRequestId};
use crate::http::handlers::owner::{cache_of, for_worker, message, relay};
use crate::http::member::Member;

/// The route's parameters by name, since an organization's address has one more before them.
#[derive(serde::Deserialize)]
pub struct JoinRequestAddress {
    cache: String,
    id: String,
}

#[laravel::input]
#[validate(anyone)]
pub struct Decision {
    #[validate(required, max_length(16))]
    pub state: String,
}

pub async fn store(
    Authenticated(member): Authenticated<Member>,
    client: Inject<CacheClient>,
    Params(JoinRequestAddress { cache: address, id }): Params<JoinRequestAddress>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    if let Some(refusal) = for_worker(input.request()) {
        return Ok(refusal);
    }
    let cache = cache_of(&address)?;
    let id: JoinRequestId = id.parse().map_err(|_| laravel::abort(404))?;
    let decision = match input.state.as_str() {
        "approved" => JoinDecision::Approved,
        "rejected" => JoinDecision::Rejected,
        _ => {
            return Ok(message(
                StatusCode::UNPROCESSABLE_ENTITY,
                "A decision is approved or rejected.",
            ));
        }
    };

    match client.decide_join_request(&member.token, &cache, &id, decision).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(error) => relay(error),
    }
}
