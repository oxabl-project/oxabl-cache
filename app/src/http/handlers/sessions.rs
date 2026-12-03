//! `DELETE /session`: sign-out.

use laravel::inertia::{self, HttpResponse};
use laravel::prelude::*;

use crate::cache::{CacheClient, Error};
use crate::http::member::Member;

/// Revokes the session on the server, forgets everything the app kept, and clears Inertia's
/// history so Back shows nothing of it. A server that refuses still leaves the member signed out.
pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    session: Session,
    client: Inject<CacheClient>,
) -> laravel::Result<HttpResponse> {
    match client.sign_out(&member.token).await {
        Ok(()) | Err(Error::Unauthenticated) => {}
        Err(error) => tracing::warn!(%error, "the cache server did not revoke a session at sign-out"),
    }
    session.invalidate()?;
    inertia::clear_history()?;

    let tenant = member
        .tenant_in_address
        .map(|tenant| format!("tenant={tenant}&"))
        .unwrap_or_default();

    inertia::location(format!("/sign-in?{tenant}reason=signedout"))
}
