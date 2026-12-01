use laravel::prelude::*;
use laravel::validation::invalid;
use oxabl_cache_core::Error;

use crate::http::handlers::caches;
use crate::services::caches::CacheEngine;

/// The session key of the cache credential the page signs in with.
pub const TOKEN: &str = "oxabl_token";

#[laravel::input]
#[validate(anyone)]
pub struct NewSession {
    #[validate(required)]
    pub token: String,
}

pub async fn store(
    session: Session,
    caches: Inject<CacheEngine>,
    Valid(input): Valid<NewSession>,
) -> laravel::Result<Redirect> {
    match caches.authenticate(&input.token).await {
        Ok(_) => {}
        Err(Error::Unauthenticated) => invalid!(token => "This token is not valid."),
        Err(error) => return Err(error.into()),
    }

    session.regenerate()?;
    session.put(TOKEN, input.token);

    Ok(redirect!(caches::index))
}

pub async fn destroy(session: Session) -> laravel::Result<Redirect> {
    session.invalidate()?;

    Ok(redirect!(caches::index))
}
