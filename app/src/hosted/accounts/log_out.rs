//! `POST /log-out`: the account logs out. The browser session ends with it, and with it any cache
//! session a member signed in to here, which the cache server is asked to revoke first.

use laravel::auth::{Auth, RequestGuard};
use laravel::inertia::{self, HttpResponse};
use laravel::prelude::*;

use crate::cache::CacheClient;
use crate::http::member::MemberSession;
use crate::models::User;

pub async fn store(auth: Auth<User>, request: Request) -> laravel::Result<HttpResponse> {
    if let Ok(Some(member)) = MemberSession.user(&request).await {
        let revoked = match laravel::container::resolve::<CacheClient>().await {
            Ok(client) => client.sign_out(&member.token).await.map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = revoked {
            tracing::warn!(%error, "the cache server did not revoke a session at log-out");
        }
    }
    auth.logout().await?;
    inertia::clear_history()?;

    inertia::location("/log-in")
}
