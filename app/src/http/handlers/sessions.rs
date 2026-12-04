//! `DELETE /session`: sign-out of a cache.

use laravel::inertia::{self, HttpResponse};
use laravel::prelude::*;

use crate::cache::{CacheClient, Error};
use crate::http::member::{Member, Place};
use crate::http::sign_in::{PENDING_PROOF, PROOF};

/// Revokes the session on the server, forgets what the app kept of it, and clears Inertia's
/// history so Back shows nothing of it. A server that refuses still leaves the member signed out.
///
/// Self-hosted, the browser session holds nothing else and ends. In the hosted service only this
/// organization's cache session and its pending checks go, under a new session id: the account
/// stays logged in and the other organizations' cache sessions stay.
pub async fn destroy(
    Authenticated(member): Authenticated<Member>,
    session: Session,
    client: Inject<CacheClient>,
) -> laravel::Result<HttpResponse> {
    match client.sign_out(&member.token).await {
        Ok(()) | Err(Error::Unauthenticated) => {}
        Err(error) => tracing::warn!(%error, "the cache server did not revoke a session at sign-out"),
    }
    match &member.place {
        Place::Root => session.invalidate()?,
        Place::Organization(_) => {
            Member::forget(&session, &member.place);
            for key in [PENDING_PROOF, PROOF] {
                let organization = session.get::<serde_json::Value>(key).and_then(|value| {
                    value
                        .get("organization")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                });
                if organization.as_deref() == member.place.organization() {
                    session.forget(key);
                }
            }
            session.regenerate()?;
            session.regenerate_token()?;
        }
    }
    inertia::clear_history()?;

    let tenant = member
        .tenant_in_address
        .filter(|_| member.place == Place::Root)
        .map(|tenant| format!("tenant={tenant}&"))
        .unwrap_or_default();

    inertia::location(format!("{}?{tenant}reason=signedout", member.place.path("/sign-in")))
}
