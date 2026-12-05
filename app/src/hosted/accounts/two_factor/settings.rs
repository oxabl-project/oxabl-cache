//! `/account/two-factor`: two-factor sign-in on the account, behind a recent re-authentication
//! (with the second factor once it is on).
//!
//! - `GET` shows whether it is on. During the setup it shows the secret as text and as a QR code
//!   (`GET /account/two-factor/qr.svg`, an image the server draws), and nowhere after.
//! - `POST` starts the setup with a new secret; `POST /account/two-factor/confirmation` turns it on
//!   when the app's code is right, and its answer shows the ten recovery codes, once.
//! - `POST /account/two-factor/recovery-codes` replaces the recovery codes and shows the new ones,
//!   once; `DELETE` turns two-factor sign-in off.

use laravel::axum::http::header;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::Serialize;

use super::{BY_ACCOUNT, check_setup, codes_left, disable, enable, new_codes, start, totp, wrong_code};
use crate::hosted::accounts::recent;
use crate::models::{AccountAction, User};

pub const SETTINGS_PATH: &str = "/account/two-factor";
const QR_PATH: &str = "/account/two-factor/qr.svg";

/// The secret in groups of four, as a person types it into an app.
fn grouped(secret: &str) -> String {
    secret
        .as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The secret of a setup that is not confirmed yet.
fn setup_secret(user: &User) -> Option<&str> {
    match user.two_factor_enabled_at {
        Some(_) => None,
        None => user.two_factor_secret.as_deref().map(String::as_str),
    }
}

/// The setup as the page shows it: the secret to type, and the address of its QR code.
#[derive(Serialize)]
struct Setup {
    secret: String,
    qr: &'static str,
}

pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let setup = setup_secret(&user).map(|secret| Setup {
        secret: grouped(secret),
        qr: QR_PATH,
    });
    let left = match user.has_two_factor() {
        true => Some(codes_left(&user).await?),
        false => None,
    };

    Ok(inertia::render(
        "TwoFactor",
        props! {
            enabled => user.has_two_factor(),
            setup => setup,
            codes_left => left,
            operator => user.operator_since.is_some(),
        },
    ))
}

/// Starts the setup. An account that has it on turns it off first.
pub async fn store(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    if !user.has_two_factor() {
        start(&user).await?;
    }

    Ok(Redirect::to(SETTINGS_PATH))
}

/// The setup's secret as a QR code of its `otpauth://` address; 404 outside a setup.
pub async fn qr(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    let Some(secret) = setup_secret(&user) else {
        return Err(laravel::abort(404));
    };
    let uri = totp::otpauth_uri(&laravel::config().app.name, &user.email, secret);

    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        totp::qr_svg(&uri),
    )
        .into_response())
}

#[laravel::input]
#[validate(authenticated)]
pub struct SetupCode {
    #[validate(required, max_length(64))]
    code: String,
}

/// Turns two-factor sign-in on when the app's code is right, and shows the recovery codes once.
pub async fn confirm(
    Authenticated(user): Authenticated<User>,
    session: Session,
    Valid(form): Valid<SetupCode>,
) -> laravel::Result<Response> {
    if setup_secret(&user).is_none() {
        return Ok(Redirect::to(SETTINGS_PATH).into_response());
    }
    if !check_setup(&user, &form.code).await? {
        return Ok(wrong_code(SETTINGS_PATH).into_response());
    }
    let codes = enable(&user).await?;
    recent::add_second_factor(&session, &user);

    Ok(recovery_codes_page(codes, true).into_response())
}

/// New recovery codes in place of the old ones, shown once.
pub async fn recovery_codes(Authenticated(user): Authenticated<User>) -> laravel::Result<Response> {
    if !user.has_two_factor() {
        return Ok(Redirect::to(SETTINGS_PATH).into_response());
    }
    let codes = new_codes(&user).await?;

    Ok(recovery_codes_page(codes, false).into_response())
}

fn recovery_codes_page(codes: Vec<String>, turned_on: bool) -> Page {
    inertia::render(
        "TwoFactorRecoveryCodes",
        props! { codes => codes, turned_on => turned_on },
    )
}

/// The addresses of the two writes that answer with the codes: opened again, they go back to the
/// settings, and show no code.
pub async fn back_to_settings() -> Redirect {
    Redirect::to(SETTINGS_PATH)
}

pub async fn destroy(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    if user.has_two_factor() {
        disable(&user, BY_ACCOUNT, AccountAction::TwoFactorDisabled, None).await?;
    }

    Ok(Redirect::to(SETTINGS_PATH).with("status", "Two-factor sign-in is off."))
}
