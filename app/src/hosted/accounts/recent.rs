//! Recent re-authentication: a password confirmed, or for an account without a password a fresh
//! sign-in with one of its providers, in the last ten minutes, and the code of its second factor
//! when the account has two-factor sign-in on. Linking and unlinking a provider need it, and so do
//! the two-factor settings, the identity provider wizard, the deletion, the billing writes and the
//! console's writes.
//!
//! A write sent without a recent confirmation is not lost: it is held in the session while the
//! person confirms, and its page sends it again after the confirmation, or comes back with its
//! form filled in when it holds a secret ([`HeldWrite`]).

use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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

    go_back(session, user)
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

    go_back(session, user)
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
fn take_return_to(session: &Session) -> String {
    session
        .pull::<String>(RETURN_TO)
        .filter(|path| path.starts_with('/') && !path.starts_with("//"))
        .unwrap_or_else(|| "/account".to_owned())
}

/// Back after a confirmation of `user`. A write held for the page it goes back to is armed for
/// that page's next view; any other held write is dropped.
fn go_back(session: &Session, user: &User) -> Redirect {
    let back = take_return_to(session);
    if let Some(mut held) = session.get::<HeldWrite>(HELD_WRITE) {
        if held.user_id == user.id && held.is_fresh() && held.page == back {
            held.armed = true;
            session.put(HELD_WRITE, held);
        } else {
            session.forget(HELD_WRITE);
        }
    }

    Redirect::to(back)
}

/// Lets a request through only after a recent re-authentication; else it goes to
/// `/confirm-password`. A page asked for with `GET` is opened again after it; a write comes back
/// to its page, held there for the person (see [`HeldWrite`]).
#[middleware]
pub async fn require_recent_auth(request: Request, next: Next) -> laravel::Result<Response> {
    let page = if request.path().starts_with("/account/two-factor") {
        "/account/two-factor"
    } else {
        "/account"
    };
    let page = page.to_owned();

    require(request, next, &page).await
}

/// Runs `next` after a recent re-authentication; else asks for one (see
/// [`ask_for_confirmation`]). `page` is the page a write comes back to.
pub async fn require(request: Request, next: Next, page: &str) -> laravel::Result<Response> {
    if confirmed_now(&request).await? {
        return Ok(next.run(request).await);
    }

    Ok(ask_for_confirmation(request, page).await)
}

/// Whether the request's account re-authenticated in the last ten minutes.
pub async fn confirmed_now(request: &Request) -> laravel::Result<bool> {
    let user: Option<User> = request.user().await?;
    let session = request.session()?;

    Ok(user.is_some_and(|user| is_recent(session, &user)))
}

/// Sends the person to `/confirm-password`. A page asked for with `GET` is opened again after it.
/// A write, whose address cannot be opened again, comes back to `page` and is held for it: after
/// the confirmation the page sends it once more, or, when it holds a secret, comes back with its
/// other fields filled in.
pub async fn ask_for_confirmation(mut request: Request, page: &str) -> Response {
    let Ok(session) = request.session().cloned() else {
        return Redirect::to("/confirm-password").into_response();
    };
    if request.method() == laravel::http::Method::GET {
        let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
        session.put(RETURN_TO, path.to_owned());
        session.forget(HELD_WRITE);
        return Redirect::to("/confirm-password").into_response();
    }
    session.put(RETURN_TO, page.to_owned());
    session.forget(HELD_WRITE);
    let user: Option<User> = request.user().await.ok().flatten();
    if let Some(user) = user
        && let Some(held) = HeldWrite::of(&mut request, &user, page).await
    {
        session.put(HELD_WRITE, held);
    }

    Redirect::to("/confirm-password").into_response()
}

/// A write held for the person to confirm who they are: the write a gated route was sent, its
/// account, and the page it was sent from. It lives in the session only, so it never passes to
/// another browser session. It is armed by a confirmation of the same account that goes back to
/// that page, then handed to that page's next view once, and it ends with the confirmation window.
/// A secret the person typed is never kept: its field is named in `retype`, and the page comes back
/// with the other fields filled in instead of sending the write again.
#[derive(Clone, Serialize, Deserialize)]
struct HeldWrite {
    id: String,
    user_id: i64,
    at: i64,
    method: String,
    url: String,
    page: String,
    data: Map<String, Value>,
    retype: Vec<String>,
    armed: bool,
}

/// The session key of the held write.
const HELD_WRITE: &str = "account_confirm_held_write";
/// A held write (fields, names to type again and address) larger than this, as JSON, is not kept: the session is no store for uploads.
const HELD_WRITE_BYTES_MAX: usize = 4 * 1024;
const HELD_WRITE_ID_CHARS: usize = 24;
/// Parts of a field's name that mark a secret: a password, a second factor's code, a client
/// secret, a token, a card.
const SECRET_NAME_PARTS: [&str; 7] = ["password", "secret", "code", "token", "card", "cvc", "cvv"];
/// The framework's own fields, which never belong to the person's write.
const FRAMEWORK_FIELDS: [&str; 2] = ["_token", "_method"];

/// Whether a field named `name` may hold a secret the person typed.
pub fn is_secret_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_NAME_PARTS.iter().any(|part| name.contains(part))
}

impl HeldWrite {
    async fn of(request: &mut Request, user: &User, page: &str) -> Option<Self> {
        request.load_input().await.ok()?;
        let mut data = request.parse::<Map<String, Value>>().ok()?;
        for field in FRAMEWORK_FIELDS {
            data.remove(field);
        }
        let mut retype = Vec::new();
        strip_secrets(&mut data, "", &mut retype);
        let held = Self {
            id: laravel::str::random(HELD_WRITE_ID_CHARS),
            user_id: user.id,
            at: now(),
            method: request.method().as_str().to_ascii_lowercase(),
            url: request
                .uri()
                .path_and_query()
                .map_or("/", |path| path.as_str())
                .to_owned(),
            page: page.to_owned(),
            data,
            retype,
            armed: false,
        };

        (serde_json::to_vec(&held).ok()?.len() <= HELD_WRITE_BYTES_MAX).then_some(held)
    }

    fn is_fresh(&self) -> bool {
        now() - self.at < RECENT_SECONDS
    }
}

/// Takes every field whose name marks a secret out of `data`, at any depth and inside arrays, and
/// names it in `found`.
fn strip_secrets(data: &mut Map<String, Value>, prefix: &str, found: &mut Vec<String>) {
    let secrets: Vec<String> = data.keys().filter(|name| is_secret_field(name)).cloned().collect();
    for name in secrets {
        data.remove(&name);
        found.push(format!("{prefix}{name}"));
    }
    for (name, value) in data.iter_mut() {
        strip_secrets_in(value, &format!("{prefix}{name}."), found);
    }
}

fn strip_secrets_in(value: &mut Value, prefix: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(inner) => strip_secrets(inner, prefix, found),
        Value::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                strip_secrets_in(item, &format!("{prefix}{index}."), found);
            }
        }
        _ => {}
    }
}

/// Holds a write whose fields are all secrets, from a handler that checks the confirmation
/// itself: after the confirmation its page comes back with the fields to type again named.
pub fn hold_secret_write(session: &Session, user: &User, method: &str, url: &str, page: &str, fields: &[&str]) {
    session.put(RETURN_TO, page.to_owned());
    session.put(
        HELD_WRITE,
        HeldWrite {
            id: laravel::str::random(HELD_WRITE_ID_CHARS),
            user_id: user.id,
            at: now(),
            method: method.to_owned(),
            url: url.to_owned(),
            page: page.to_owned(),
            data: Map::new(),
            retype: fields.iter().map(|field| (*field).to_owned()).collect(),
            armed: false,
        },
    );
}

/// The held write for the page this request views, once: shared with the page as `held_write`,
/// for the page to send again or to fill its form with. Only a page view takes it: a `GET` that
/// asks for HTML or an Inertia page, not a prefetch or a partial reload. A view of another page
/// after the confirmation drops it, and so does its end or another account. A hold not yet armed
/// lives only while the person stays on the confirmation pages.
pub async fn take_held_write(request: &Request) -> laravel::Result<Option<Value>> {
    let Ok(session) = request.session() else {
        return Ok(None);
    };
    let Some(held) = session.get::<HeldWrite>(HELD_WRITE) else {
        return Ok(None);
    };
    if !is_page_view(request) {
        return Ok(None);
    }
    let user: Option<User> = request.user().await?;
    let Some(user) = user.filter(|user| user.id == held.user_id) else {
        session.forget(HELD_WRITE);
        return Ok(None);
    };
    if !held.is_fresh() {
        session.forget(HELD_WRITE);
        return Ok(None);
    }
    if !held.armed {
        // The person left the confirmation: the write they walked away from is dropped.
        if !is_confirmation_page(request.path()) {
            session.forget(HELD_WRITE);
        }
        return Ok(None);
    }
    session.forget(HELD_WRITE);
    if request.path() != held.page || !is_recent(session, &user) {
        return Ok(None);
    }

    Ok(Some(serde_json::json!({
        "id": held.id,
        "method": held.method,
        "url": held.url,
        "data": held.data,
        "retype": held.retype,
    })))
}

/// The pages a confirmation passes through: the password, the second factor, and the return from a
/// provider that confirms an account without a password.
fn is_confirmation_page(path: &str) -> bool {
    path == "/confirm-password"
        || path == SECOND_FACTOR_PATH
        || path
            .strip_prefix("/auth/")
            .and_then(|rest| rest.strip_suffix("/callback"))
            .is_some_and(|provider| !provider.is_empty() && !provider.contains('/'))
}

fn is_page_view(request: &Request) -> bool {
    request.method() == laravel::http::Method::GET
        && !request.prefetch()
        && request.header("x-inertia-partial-data").is_none()
        && request.header("x-inertia-partial-except").is_none()
        && (request.header("x-inertia").is_some() || request.accepts(&["text/html"]))
}
