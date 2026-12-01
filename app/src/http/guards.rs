use laravel::auth::{Authenticatable, RequestGuard};
use laravel::container::singleton;
use laravel::hash::PasswordHash;
use laravel::prelude::*;
use oxabl_cache_core::Error;
use oxabl_cache_core::domain::principal::Caller;

use crate::services::caches::CacheEngine;

/// A caller of the cache API, authenticated by a token or a session of the core.
#[derive(Clone)]
pub struct Member(pub Caller);

impl Authenticatable for Member {
    type Id = String;

    fn auth_id(&self) -> String {
        self.0.principal.to_string()
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// The `Authorization: Bearer` credential of the cache protocol. A missing or unknown one is the
/// protocol's `unauthenticated` error, not Laravel's own 401, so the client sees one envelope...
#[singleton]
pub struct Bearer;

impl RequestGuard for Bearer {
    type User = Member;

    async fn user(&self, request: &Request) -> laravel::Result<Option<Member>> {
        let token = request.bearer_token().ok_or(Error::Unauthenticated)?;
        let caches = laravel::resolve::<CacheEngine>().await?;

        Ok(Some(Member(caches.authenticate(token).await?)))
    }
}
