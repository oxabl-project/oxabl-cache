//! `POST /log-out`: the account logs out. The browser session ends with it, and with it every
//! cache session a member signed in to here, one for each organization, which the cache server is
//! asked to revoke first.

use laravel::auth::Auth;
use laravel::inertia::{self, HttpResponse};
use laravel::prelude::*;

use crate::cache::CacheClient;
use crate::http::member::Member;
use crate::models::User;

pub async fn store(auth: Auth<User>, session: Session) -> laravel::Result<HttpResponse> {
    let tokens = Member::every_token(&session);
    if !tokens.is_empty() {
        match laravel::container::resolve::<CacheClient>().await {
            Ok(client) => {
                for token in &tokens {
                    if let Err(error) = client.sign_out(token).await {
                        tracing::warn!(%error, "the cache server did not revoke a session at log-out");
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "the cache server did not revoke a session at log-out"),
        }
    }
    auth.logout().await?;
    inertia::clear_history()?;

    inertia::location("/log-in")
}
