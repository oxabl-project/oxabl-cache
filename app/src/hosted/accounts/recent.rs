//! Recent re-authentication: a password confirmed, or for an account without a password a fresh
//! sign-in with one of its providers, in the last ten minutes, and the code of its second factor
//! when the account has two-factor sign-in on. Linking and unlinking a provider need it, and so do
//! the two-factor settings, the identity provider wizard, the deletion and the console's writes.

use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::User;

/// How long a confirmation lasts.
pub const RECENT_SECONDS: i64 = 10 * 60;

const CONFIRMED: &str = "account_confirmed";
const RETURN_TO: &str = "account_confirm_return_to";
/// The first factor of a re-authentication passed, and the second is asked for.
const PENDING: &str = "account_confirm_pending";
/// The page that asks for the second factor of a re-authentication.
pub const SECOND_FACTOR_PATH: &str = "/confirm-password/two-factor";

/// Who confirmed, and when, in Unix seconds, and whether a second factor was part of it. The
/// account is stored too, so a confirmation never passes to another account in the same browser
/// session.
#[derive(Serialize, Deserialize)]
struct Confirmed {
    user_id: i64,
    at: i64,
    #[serde(default)]
    second_factor: bool,
}

/// The first factor of a re-authentication, waiting for the second.
#[derive(Serialize, Deserialize)]
struct Pending {
    user_id: i64,
    at: i64,
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

fn confirm(session: &Session, user: &User, second_factor: bool) {
    session.forget(PENDING);
    session.put(
        CONFIRMED,
        Confirmed {
            user_id: user.id,
            at: now(),
            second_factor,
        },
    );
}

/// `user` passed the first factor of a re-authentication (the password, or a provider). An
/// account without two-factor sign-in is confirmed now and goes back; one with it is asked for
/// its code.
pub fn first_factor_passed(session: &Session, user: &User) -> Redirect {
    if user.has_two_factor() {
        session.put(
            PENDING,
            Pending {
                user_id: user.id,
                at: now(),
            },
        );
        return Redirect::to(SECOND_FACTOR_PATH);
    }
    confirm(session, user, false);

    Redirect::to(take_return_to(session))
}

/// Whether `user` passed the first factor of a re-authentication in the last ten minutes and
/// the second is still asked for.
pub fn waits_for_second_factor(session: &Session, user: &User) -> bool {
    session
        .get::<Pending>(PENDING)
        .is_some_and(|pending| pending.user_id == user.id && now() - pending.at < RECENT_SECONDS)
}

/// `user` gave the right code after the first factor: confirmed now, and back.
pub fn second_factor_passed(session: &Session, user: &User) -> Redirect {
    confirm(session, user, true);

    Redirect::to(take_return_to(session))
}

/// The setup of two-factor sign-in proved the app's code within a recent confirmation, so that
/// confirmation counts with a second factor until it ends.
pub fn add_second_factor(session: &Session, user: &User) {
    if let Some(mut confirmed) = session.get::<Confirmed>(CONFIRMED)
        && confirmed.user_id == user.id
    {
        confirmed.second_factor = true;
        session.put(CONFIRMED, confirmed);
    }
}

/// Whether `user` re-authenticated in the last ten minutes, with the second factor when the
/// account has two-factor sign-in on. A confirmation made before it was turned on does not count.
pub fn is_recent(session: &Session, user: &User) -> bool {
    session.get::<Confirmed>(CONFIRMED).is_some_and(|confirmed| {
        confirmed.user_id == user.id
            && now() - confirmed.at < RECENT_SECONDS
            && (confirmed.second_factor || !user.has_two_factor())
    })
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
        let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
        session.put(RETURN_TO, path.to_owned());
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
