use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use oxabl_cache_core::Error;
use serde_json::Value;

use crate::http::handlers::{me, sessions};
use crate::services::caches::CacheEngine;

/// The caches the signed-in member can see, or the sign-in form when nobody is signed in.
pub async fn index(session: Session, caches: Inject<CacheEngine>) -> laravel::Result<Page> {
    let Some(token) = session.get::<String>(sessions::TOKEN) else {
        return Ok(page(None));
    };

    match caches.authenticate(&token).await {
        Ok(caller) => Ok(page(Some(me::body(&caches.me(&caller).await?)))),
        Err(Error::Unauthenticated) => {
            session.forget(sessions::TOKEN);
            Ok(page(None))
        }
        Err(error) => Err(error.into()),
    }
}

fn page(me: Option<Value>) -> Page {
    inertia::render("Caches", props! { me })
}
