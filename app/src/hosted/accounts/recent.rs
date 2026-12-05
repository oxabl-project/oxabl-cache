//! Recent re-authentication: a password confirmed, or for an account without a password a fresh
//! sign-in with one of its providers, in the last ten minutes. Linking and unlinking a provider
//! need it, and so does the identity provider wizard.

use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::User;

/// How long a confirmation lasts.
pub const RECENT_SECONDS: i64 = 10 * 60;

const CONFIRMED: &str = "account_confirmed";
const RETURN_TO: &str = "account_confirm_return_to";

/// Who confirmed, and when, in Unix seconds. The account is stored too, so a confirmation never
/// passes to another account in the same browser session.
#[derive(Serialize, Deserialize)]
struct Confirmed {
    user_id: i64,
    at: i64,
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// Records that `user` re-authenticated now.
pub fn confirm(session: &Session, user: &User) {
    session.put(
        CONFIRMED,
        Confirmed {
            user_id: user.id,
            at: now(),
        },
    );
}

/// Whether `user` re-authenticated in the last ten minutes.
pub fn is_recent(session: &Session, user: &User) -> bool {
    session
        .get::<Confirmed>(CONFIRMED)
        .is_some_and(|confirmed| confirmed.user_id == user.id && now() - confirmed.at < RECENT_SECONDS)
}

/// Where to go after a confirmation: the page that asked for it, or the account page.
pub fn take_return_to(session: &Session) -> String {
    session
        .pull::<String>(RETURN_TO)
        .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        .unwrap_or_else(|| "/account".to_owned())
}

/// Lets a request through only after a recent re-authentication; else it goes to
/// `/confirm-password`, and a page asked for with `GET` is opened again after it.
#[middleware]
pub async fn require_recent_auth(request: Request, next: Next) -> laravel::Result<Response> {
    let user: Option<User> = request.user().await?;
    let session = request.session()?;
    if user.is_some_and(|user| is_recent(session, &user)) {
        return Ok(next.run(request).await);
    }

    Ok(ask_for_confirmation(&request))
}

/// Sends the person to `/confirm-password`; a page asked for with `GET` is opened again after it.
pub fn ask_for_confirmation(request: &Request) -> Response {
    if request.method() == laravel::http::Method::GET
        && let Ok(session) = request.session()
    {
        session.put(RETURN_TO, request.uri().to_string());
    }

    Redirect::to("/confirm-password").into_response()
}

/// Sends the person to `/confirm-password` and, after it, to `return_to`: for a write, whose own
/// address cannot be opened again.
pub fn ask_for_confirmation_then(request: &Request, return_to: &str) -> Response {
    if let Ok(session) = request.session() {
        session.put(RETURN_TO, return_to.to_owned());
    }

    Redirect::to("/confirm-password").into_response()
}
