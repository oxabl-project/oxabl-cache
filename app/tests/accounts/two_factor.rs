//! Two-factor sign-in: the setup, the second factor of every sign-in (a password or a provider)
//! and of every re-authentication, recovery codes, the throttles, turning it off, the deployer's
//! reset, and that no secret or recovery code leaves the setup.

use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use app::models::{AccountAuditEntry, RecoveryCode, SocialAccount, User};
use laravel::auth::social::{self, Provider};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

use crate::support::{PASSWORD, account, hosted, log_in, self_hosted, session_id};
use crate::totp::{SECRET, code_at, code_now, step_now, turned_on};

const EMAIL: &str = "ada@example.test";
const WRONG: &str = "The code is wrong.";
/// A time in the middle of a step, so a test's codes do not cross into the next one.
const START: i64 = 1_796_000_015;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).expect("a time")
}

/// An address no other request of the tests has, so the address throttles stay out of the way
/// of the tests that are not about them.
fn next_address() -> IpAddr {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let [_, b, c, d] = NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    IpAddr::V4(Ipv4Addr::new(10, b, c, d))
}

/// The first factor of a log-in for an account with two-factor sign-in: no session yet.
async fn first_factor(app: &Application, email: &str) -> TestResponse {
    let response = app
        .post("/log-in")
        .with_ip(next_address())
        .form([("email", email), ("password", PASSWORD)])
        .await;
    response.assert_redirect_to("/two-factor-challenge").assert_guest();

    response
}

async fn give_code(app: &Application, after: &TestResponse, code: &str) -> TestResponse {
    app.post("/two-factor-challenge")
        .with_ip(next_address())
        .with_cookies_from(after)
        .form([("code", code)])
        .await
}

/// The flashed message of the `code` field.
fn code_error(response: &TestResponse) -> Value {
    response
        .session("errors.default.code.0")
        .cloned()
        .unwrap_or(Value::Null)
}

#[laravel::test(app = hosted)]
async fn the_rfc_6238_test_vectors_sign_in(app: Application) {
    // RFC 6238, appendix B: the SHA-1 key and its eight-digit codes; an app shows their last six.
    const RFC_KEY: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    const VECTORS: [(i64, &str); 5] = [
        (59, "94287082"),
        (1_111_111_109, "07081804"),
        (1_111_111_111, "14050471"),
        (1_234_567_890, "89005924"),
        (2_000_000_000, "69279037"),
    ];
    // The last vector is in 2603, past the times a test may travel to: the app's TOTP gives it.
    let key = app::hosted::accounts::two_factor::totp::base32_decode(RFC_KEY).expect("base32");
    assert_eq!(key, b"12345678901234567890");
    assert_eq!(
        app::hosted::accounts::two_factor::totp::code(&key, 20_000_000_000 / 30),
        "353130"
    );
    let user = turned_on(&account(EMAIL).await).await;
    update!(User::query().filter(User::id.eq(user.id)) { two_factor_secret: Some(RFC_KEY) })
        .await
        .expect("the RFC key");

    for (time, eight_digits) in VECTORS {
        let code = &eight_digits[2..];
        assert_eq!(code_at(RFC_KEY, time / 30), code, "the test's own app at {time}");
        app.travel_to(at(time));
        let pending = first_factor(&app, EMAIL).await;
        give_code(&app, &pending, code)
            .await
            .assert_redirect_to("/account")
            .assert_authenticated_as(&user);
    }
}

#[laravel::test(app = hosted)]
async fn a_sign_in_holds_no_session_until_the_code_is_right(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;
    let guest = app.get("/log-in").await;

    let pending = app
        .post("/log-in")
        .with_cookies_from(&guest)
        .form([("email", EMAIL), ("password", PASSWORD)])
        .await;
    pending.assert_redirect_to("/two-factor-challenge").assert_guest();
    assert_ne!(session_id(&app, &guest), session_id(&app, &pending), "a new session id");
    app.get("/account")
        .with_cookies_from(&pending)
        .await
        .assert_redirect_to("/log-in");
    app.get("/two-factor-challenge")
        .with_cookies_from(&pending)
        .await
        .assert_ok()
        .assert_inertia()
        .component("TwoFactorChallenge")
        .equals("purpose", "sign_in");

    let wrong = give_code(&app, &pending, "000000").await;
    wrong
        .assert_redirect_to("/two-factor-challenge")
        .assert_guest()
        .assert_invalid(&["code"]);
    assert_eq!(code_error(&wrong), WRONG);
    wrong.assert_session_missing_input("code");
    let unlike = give_code(&app, &wrong, "not a code at all").await;
    unlike.assert_guest();
    assert_eq!(
        code_error(&unlike),
        WRONG,
        "a wrong code of any form gets the same words"
    );

    // A code the form refuses (over 64 characters) is not kept as old input either.
    let too_long = "fake-recovery-code-pasted-twice-".repeat(3);
    let refused = give_code(&app, &unlike, &too_long).await;
    refused.assert_guest().assert_invalid(&["code"]);
    refused.assert_session_missing_input("code");

    let right = give_code(&app, &refused, &code_now(SECRET)).await;
    right.assert_redirect_to("/account").assert_authenticated_as(&user);
    app.get("/account").with_cookies_from(&right).await.assert_ok();
}

#[laravel::test(app = hosted)]
async fn an_account_without_two_factor_sign_in_logs_in_with_the_password_alone(app: Application) {
    account(EMAIL).await;

    log_in(&app, EMAIL).await.assert_redirect_to("/account");
}

#[laravel::test(app = hosted)]
async fn the_step_before_and_after_pass_and_a_code_never_works_twice(app: Application) {
    app.travel_to(at(START));
    turned_on(&account(EMAIL).await).await;
    let now = step_now();

    for (step, why) in [(now - 2, "expired"), (now + 2, "not yet")] {
        let pending = first_factor(&app, EMAIL).await;
        let refused = give_code(&app, &pending, &code_at(SECRET, step)).await;
        refused.assert_guest();
        assert_eq!(code_error(&refused), WRONG, "{why}");
    }
    let before = first_factor(&app, EMAIL).await;
    give_code(&app, &before, &code_at(SECRET, now - 1))
        .await
        .assert_authenticated();
    let after = first_factor(&app, EMAIL).await;
    give_code(&app, &after, &code_at(SECRET, now + 1))
        .await
        .assert_authenticated();

    for (step, why) in [(now + 1, "used twice"), (now, "older than the last one accepted")] {
        let pending = first_factor(&app, EMAIL).await;
        let refused = give_code(&app, &pending, &code_at(SECRET, step)).await;
        refused.assert_guest();
        assert_eq!(code_error(&refused), WRONG, "{why}");
    }
    app.travel(60.seconds());
    let later = first_factor(&app, EMAIL).await;
    give_code(&app, &later, &code_now(SECRET)).await.assert_authenticated();
}

#[laravel::test(app = hosted)]
async fn a_sign_in_waits_five_minutes_for_its_code(app: Application) {
    app.travel_to(at(START));
    turned_on(&account(EMAIL).await).await;
    let pending = first_factor(&app, EMAIL).await;

    app.travel(5.minutes());
    let late = give_code(&app, &pending, &code_now(SECRET)).await;
    late.assert_redirect_to("/log-in").assert_guest();
    app.get("/two-factor-challenge")
        .with_cookies_from(&late)
        .await
        .assert_redirect_to("/log-in");
}

/// The hosted service with all three providers set up.
fn every_provider() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("GOOGLE_CLIENT_ID", "google-client.example.test")
        .with_env("GOOGLE_CLIENT_SECRET", "google-secret-value")
        .with_env("GITHUB_CLIENT_ID", "github-client")
        .with_env("GITHUB_CLIENT_SECRET", "github-secret-value")
        .with_env("MICROSOFT_CLIENT_ID", "microsoft-client")
        .with_env("MICROSOFT_CLIENT_SECRET", "microsoft-secret-value")
        .create()
}

async fn through(app: &Application, start: TestRequest, provider: &str) -> TestResponse {
    let left = start.await;
    left.assert_redirect();
    app.get(format!("/auth/{provider}/callback"))
        .with_cookies_from(&left)
        .await
}

#[laravel::test(app = every_provider)]
async fn each_providers_sign_in_asks_for_the_code(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;
    let providers = [Provider::GOOGLE, Provider::GITHUB, Provider::MICROSOFT];
    let mut fake = social::fake();
    for provider in &providers {
        create!(SocialAccount {
            user_id: user.id,
            provider: provider.clone(),
            subject: format!("{}-subject", provider.as_str()),
        })
        .await
        .expect("a binding");
        fake = fake.with(
            provider.clone(),
            social::User::fake(format!("{}-subject", provider.as_str())).verified_email(EMAIL),
        );
    }
    let _social = fake;

    for (index, provider) in providers.iter().enumerate() {
        let name = provider.as_str();
        let back = through(&app, app.get(format!("/auth/{name}/redirect")), name).await;
        back.assert_redirect_to("/two-factor-challenge").assert_guest();
        app.get("/account")
            .with_cookies_from(&back)
            .await
            .assert_redirect_to("/log-in");
        let step = step_now() - 1 + i64::try_from(index).expect("a small index");
        give_code(&app, &back, &code_at(SECRET, step))
            .await
            .assert_redirect_to("/account")
            .assert_authenticated_as(&user);
    }
}

/// Confirms the password of a logged-in account; returns the answer.
async fn password_step(app: &Application, session: &TestResponse) -> TestResponse {
    app.post("/confirm-password")
        .with_cookies_from(session)
        .form([("password", PASSWORD)])
        .await
}

/// Logs in through both factors; returns the response that carries the session.
async fn signed_in(app: &Application, email: &str, code: &str) -> TestResponse {
    let pending = first_factor(app, email).await;
    let response = give_code(app, &pending, code).await;
    response.assert_authenticated();

    response
}

#[laravel::test(app = hosted)]
async fn a_reauthentication_asks_for_the_code_after_the_password(app: Application) {
    app.travel_to(at(START));
    turned_on(&account(EMAIL).await).await;
    let _social = social::fake().with(Provider::GITHUB, social::User::fake("github-7"));
    let session = signed_in(&app, EMAIL, &code_at(SECRET, step_now() - 1)).await;

    app.get("/confirm-password/two-factor")
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/confirm-password");
    let password = password_step(&app, &session).await;
    password.assert_redirect_to("/confirm-password/two-factor");
    app.post("/account/providers/github")
        .with_cookies_from(&password)
        .await
        .assert_redirect_to("/confirm-password");
    app.get("/confirm-password/two-factor")
        .with_cookies_from(&password)
        .await
        .assert_ok()
        .assert_inertia()
        .component("TwoFactorChallenge")
        .equals("purpose", "confirm");

    let wrong = app
        .post("/confirm-password/two-factor")
        .with_cookies_from(&password)
        .form([("code", "000000")])
        .await;
    wrong.assert_redirect_to("/confirm-password/two-factor");
    assert_eq!(code_error(&wrong), WRONG);
    app.post("/account/providers/github")
        .with_cookies_from(&wrong)
        .await
        .assert_redirect_to("/confirm-password");

    let right = app
        .post("/confirm-password/two-factor")
        .with_cookies_from(&wrong)
        .form([("code", code_now(SECRET))])
        .await;
    right.assert_redirect_to("/account");
    app.post("/account/providers/github")
        .with_cookies_from(&right)
        .await
        .assert_redirect();
    app.get("/account/two-factor")
        .with_cookies_from(&right)
        .await
        .assert_ok();
}

#[laravel::test(app = hosted)]
async fn a_reauthentication_with_a_provider_asks_for_the_code_too(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(
        &create!(User::factory().without_password() { email: EMAIL })
            .await
            .expect("an account"),
    )
    .await;
    create!(SocialAccount {
        user_id: user.id,
        provider: Provider::GITHUB,
        subject: "github-7",
    })
    .await
    .expect("a binding");
    let _social = social::fake().with(Provider::GITHUB, social::User::fake("github-7"));
    let back = through(&app, app.get("/auth/github/redirect"), "github").await;
    let session = give_code(&app, &back, &code_at(SECRET, step_now() - 1)).await;
    session.assert_authenticated_as(&user);

    let confirmed = through(
        &app,
        app.post("/confirm-password/github").with_cookies_from(&session),
        "github",
    )
    .await;
    confirmed.assert_redirect_to("/confirm-password/two-factor");
    let asked = app.get("/account/two-factor").with_cookies_from(&confirmed).await;
    asked.assert_redirect_to("/confirm-password");
    let right = app
        .post("/confirm-password/two-factor")
        .with_cookies_from(&asked)
        .form([("code", code_now(SECRET))])
        .await;
    right.assert_redirect_to("/account/two-factor");
    app.get("/account/two-factor")
        .with_cookies_from(&right)
        .await
        .assert_ok();
}

/// What the setup through the pages leaves: the secret it showed, the recovery codes it showed
/// once, and the response after it.
struct SetUp {
    secret: String,
    codes: Vec<String>,
    session: TestResponse,
    /// Every response after the one that showed the codes, to look for them in.
    shown: TestResponse,
}

/// Logs in, confirms the password and sets two-factor sign-in up through its pages.
async fn set_up(app: &Application, email: &str) -> SetUp {
    let session = log_in(app, email).await;
    let asked = app.get("/account/two-factor").with_cookies_from(&session).await;
    asked.assert_redirect_to("/confirm-password");
    let confirmed = password_step(app, &asked).await;
    confirmed.assert_redirect_to("/account/two-factor");
    let started = app.post("/account/two-factor").with_cookies_from(&confirmed).await;
    started.assert_redirect_to("/account/two-factor");
    let page = app.get("/account/two-factor").with_cookies_from(&started).await;
    let inertia = page.assert_inertia();
    inertia
        .component("TwoFactor")
        .equals("enabled", false)
        .equals("setup.qr", "/account/two-factor/qr.svg");
    let secret: String = inertia
        .prop("setup.secret")
        .and_then(Value::as_str)
        .expect("the secret during the setup")
        .split_whitespace()
        .collect();
    assert_eq!(secret.len(), 32, "160 bits in base32");

    let shown = app
        .post("/account/two-factor/confirmation")
        .with_cookies_from(&page)
        .form([("code", code_now(&secret))])
        .await;
    shown.assert_ok();
    let codes: Vec<String> = serde_json::from_value(
        shown
            .assert_inertia()
            .component("TwoFactorRecoveryCodes")
            .equals("turned_on", true)
            .prop("codes")
            .cloned()
            .expect("the recovery codes"),
    )
    .expect("a list of codes");

    SetUp {
        secret,
        codes,
        session: page,
        shown,
    }
}

async fn audit_actions() -> Vec<(String, String, Option<String>)> {
    AccountAuditEntry::query()
        .order_by(AccountAuditEntry::id.asc())
        .get()
        .await
        .expect("the audit")
        .into_iter()
        .map(|row| (row.action, row.actor, row.reason))
        .collect()
}

#[laravel::test(app = hosted)]
async fn the_setup_turns_on_only_with_a_right_code_and_shows_the_codes_once(app: Application) {
    app.travel_to(at(START));
    let user = account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;
    let confirmed = password_step(&app, &session).await;
    let started = app.post("/account/two-factor").with_cookies_from(&confirmed).await;

    let qr = app.get("/account/two-factor/qr.svg").with_cookies_from(&started).await;
    qr.assert_ok()
        .assert_header("content-type", "image/svg+xml")
        .assert_header("cache-control", "no-store");
    let svg = qr.text();
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""), "{svg}");
    for refused in ["<script", "style", "href", " on"] {
        assert!(!svg.contains(refused), "the QR code holds {refused}");
    }

    let wrong = app
        .post("/account/two-factor/confirmation")
        .with_cookies_from(&started)
        .form([("code", "000000")])
        .await;
    wrong.assert_redirect_to("/account/two-factor");
    assert_eq!(code_error(&wrong), WRONG);
    let stored = User::find_or_fail(user.id).await.expect("the account");
    assert!(
        stored.two_factor_secret.is_some() && !stored.has_two_factor(),
        "not on yet"
    );
    assert_eq!(RecoveryCode::query().count().await.expect("a count"), 0);
    assert!(audit_actions().await.is_empty());

    app.travel(30.seconds());
    account("grace@example.test").await;
    let done = set_up(&app, "grace@example.test").await;
    assert_eq!(done.codes.len(), 10);
    let mut distinct = done.codes.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 10, "ten different codes");
    for code in &done.codes {
        assert_eq!(code.len(), 23, "four groups of five: {code}");
        assert_eq!(code.matches('-').count(), 3, "{code}");
    }
    let grace = User::first_where(User::email.eq("grace@example.test"))
        .await
        .expect("a query")
        .expect("the account");
    assert!(grace.has_two_factor());
    assert_eq!(
        audit_actions().await,
        [
            ("two_factor.enabled".to_owned(), "account".to_owned(), None),
            ("two_factor.recovery_codes_made".to_owned(), "account".to_owned(), None),
        ]
    );

    app.get("/account/two-factor/qr.svg")
        .with_cookies_from(&done.shown)
        .await
        .assert_status(404);
    app.get("/account/two-factor")
        .with_cookies_from(&done.shown)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("enabled", true)
        .equals("setup", Value::Null)
        .equals("codes_left", 10);
    app.get("/account/two-factor/confirmation")
        .with_cookies_from(&done.shown)
        .await
        .assert_redirect_to("/account/two-factor");
    app.get("/account")
        .with_cookies_from(&done.shown)
        .await
        .assert_inertia()
        .equals("account.two_factor", true);
}

#[laravel::test(app = hosted)]
async fn the_setup_needs_a_recent_reauthentication(app: Application) {
    let user = account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;

    for path in ["/account/two-factor", "/account/two-factor/qr.svg"] {
        app.get(path)
            .with_cookies_from(&session)
            .await
            .assert_redirect_to("/confirm-password");
    }
    app.post("/account/two-factor")
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/confirm-password");
    let stored = User::find_or_fail(user.id).await.expect("the account");
    assert!(stored.two_factor_secret.is_none());
}

#[laravel::test(app = hosted)]
async fn a_recovery_code_signs_in_once(app: Application) {
    app.travel_to(at(START));
    account(EMAIL).await;
    let done = set_up(&app, EMAIL).await;
    let code = done.codes[3].clone();

    let pending = first_factor(&app, EMAIL).await;
    let typed = code.to_uppercase().replace('-', " ");
    give_code(&app, &pending, &typed)
        .await
        .assert_redirect_to("/account")
        .assert_authenticated();
    assert_eq!(
        audit_actions().await.last().map(|row| row.0.as_str()),
        Some("two_factor.recovery_code_used")
    );
    assert_eq!(
        RecoveryCode::query()
            .filter(RecoveryCode::used_at.is_null())
            .count()
            .await
            .expect("a count"),
        9
    );

    let again = first_factor(&app, EMAIL).await;
    let refused = give_code(&app, &again, &code).await;
    refused.assert_guest();
    assert_eq!(code_error(&refused), WRONG);
    let other = first_factor(&app, EMAIL).await;
    give_code(&app, &other, &done.codes[4]).await.assert_authenticated();
}

const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 20));

fn address(index: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(198, 51, 100, index))
}

#[laravel::test(app = hosted)]
async fn wrong_codes_are_limited_for_each_account_from_any_address(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;
    let attempt = async |index: u8, code: &str| {
        let pending = app
            .post("/log-in")
            .with_ip(address(index))
            .form([("email", EMAIL), ("password", PASSWORD)])
            .await;
        pending.assert_redirect_to("/two-factor-challenge");
        app.post("/two-factor-challenge")
            .with_ip(address(index))
            .with_cookies_from(&pending)
            .form([("code", code)])
            .await
    };
    for index in 1..=5 {
        assert_eq!(code_error(&attempt(index, "000000").await), WRONG);
    }

    let refused = attempt(6, &code_now(SECRET)).await;
    refused.assert_status(429).assert_guest();
    let stored = User::find_or_fail(user.id).await.expect("the account");
    assert_eq!(stored.two_factor_last_step, None, "the right code was not even checked");

    app.travel(2.minutes());
    attempt(7, &code_now(SECRET)).await.assert_authenticated();
}

#[laravel::test(app = hosted)]
async fn code_checks_are_limited_for_each_address_across_accounts(app: Application) {
    app.travel_to(at(START));
    let mut pendings = Vec::new();
    for index in 0..6 {
        let email = format!("person{index}@example.test");
        turned_on(&account(&email).await).await;
        let pending = app
            .post("/log-in")
            .with_ip(address(100 + index))
            .form([("email", email.as_str()), ("password", PASSWORD)])
            .await;
        pending.assert_redirect_to("/two-factor-challenge");
        pendings.push(pending);
    }
    for pending in &pendings[..5] {
        let wrong = app
            .post("/two-factor-challenge")
            .with_ip(ADDRESS)
            .with_cookies_from(pending)
            .form([("code", "000000")])
            .await;
        assert_eq!(code_error(&wrong), WRONG);
    }

    app.post("/two-factor-challenge")
        .with_ip(ADDRESS)
        .with_cookies_from(&pendings[5])
        .form([("code", code_now(SECRET))])
        .await
        .assert_status(429);
}

/// A session of `user` whose re-authentication of now had no second factor.
fn password_only(user: &User) -> Value {
    json!({"account_confirmed": {"user_id": user.id, "at": laravel::now().timestamp().as_second()}})
}

fn with_both(user: &User) -> Value {
    json!({"account_confirmed": {
        "user_id": user.id,
        "at": laravel::now().timestamp().as_second(),
        "second_factor": true,
    }})
}

#[laravel::test(app = hosted)]
async fn turning_it_off_and_new_codes_need_a_reauthentication_with_the_code(app: Application) {
    app.travel_to(at(START));
    account(EMAIL).await;
    let done = set_up(&app, EMAIL).await;
    let user = User::first_where(User::email.eq(EMAIL))
        .await
        .expect("a query")
        .expect("the account");

    app.delete("/account/two-factor")
        .acting_as(&user)
        .with_session(password_only(&user))
        .await
        .assert_redirect_to("/confirm-password");
    app.post("/account/two-factor/recovery-codes")
        .acting_as(&user)
        .with_session(password_only(&user))
        .await
        .assert_redirect_to("/confirm-password");
    assert!(User::find_or_fail(user.id).await.expect("the account").has_two_factor());

    let renewed = app
        .post("/account/two-factor/recovery-codes")
        .acting_as(&user)
        .with_session(with_both(&user))
        .await;
    let codes: Vec<String> = serde_json::from_value(
        renewed
            .assert_inertia()
            .component("TwoFactorRecoveryCodes")
            .equals("turned_on", false)
            .prop("codes")
            .cloned()
            .expect("new codes"),
    )
    .expect("a list");
    assert_eq!(codes.len(), 10);
    assert!(codes.iter().all(|code| !done.codes.contains(code)));
    let old = first_factor(&app, EMAIL).await;
    assert_eq!(code_error(&give_code(&app, &old, &done.codes[0]).await), WRONG);

    app.delete("/account/two-factor")
        .acting_as(&user)
        .with_session(with_both(&user))
        .await
        .assert_redirect_to("/account/two-factor")
        .assert_session_has("status", "Two-factor sign-in is off.");
    let off = User::find_or_fail(user.id).await.expect("the account");
    assert!(!off.has_two_factor());
    assert!(off.two_factor_secret.is_none() && off.two_factor_last_step.is_none());
    assert_eq!(RecoveryCode::query().count().await.expect("a count"), 0);
    let actions: Vec<String> = audit_actions().await.into_iter().map(|row| row.0).collect();
    assert_eq!(
        actions,
        [
            "two_factor.enabled",
            "two_factor.recovery_codes_made",
            "two_factor.recovery_codes_made",
            "two_factor.disabled"
        ]
    );
    log_in(&app, EMAIL).await.assert_redirect_to("/account");
}

#[laravel::test(app = hosted)]
async fn a_confirmation_from_before_the_setup_does_not_count_after_it(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;

    // A confirmation of the password alone, as one made before two-factor sign-in turned on.
    app.get("/account/two-factor")
        .acting_as(&user)
        .with_session(password_only(&user))
        .await
        .assert_redirect_to("/confirm-password");
}

#[laravel::test(app = hosted)]
async fn the_deployers_reset_turns_it_off_and_is_audited(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;

    app.command(&format!("account:mfa-reset {EMAIL}")).await.assert_failed();
    app.command("account:mfa-reset nobody@example.test --reason 'lost phone'")
        .await
        .assert_failed()
        .assert_error_output_contains("no account has the email nobody@example.test");
    assert!(User::find_or_fail(user.id).await.expect("the account").has_two_factor());

    app.command(&format!(
        "account:mfa-reset {EMAIL} --reason 'lost phone; identity checked on a video call'"
    ))
    .await
    .assert_successful();
    let reset = User::find_or_fail(user.id).await.expect("the account");
    assert!(!reset.has_two_factor() && reset.two_factor_secret.is_none());
    assert_eq!(
        audit_actions().await,
        [(
            "two_factor.reset".to_owned(),
            "console".to_owned(),
            Some("lost phone; identity checked on a video call".to_owned())
        )]
    );
    log_in(&app, EMAIL).await.assert_redirect_to("/account");
}

#[laravel::test(app = self_hosted)]
async fn self_hosted_the_reset_does_not_exist(app: Application) {
    app.command("account:mfa-reset ada@example.test --reason 'lost phone'")
        .await
        .assert_failed()
        .assert_error_output_contains("belongs to the hosted service");
}

/// What the app logs while the guard lives, on this test's thread.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    fn capture() -> (Self, tracing::subscriber::DefaultGuard) {
        let logs = Self::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();

        (logs, tracing::subscriber::set_default(subscriber))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("the log")).into_owned()
    }
}

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("the log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The hosted service with its sessions in the database, so a test reads every session whole.
fn stored_sessions() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("SESSION_DRIVER", "database")
        .with_env("SESSION_ENCRYPT", "false")
        .with_env("GITHUB_CLIENT_ID", "github-client")
        .with_env("GITHUB_CLIENT_SECRET", "github-secret-value")
        .create()
}

/// Every stored session, whole.
async fn sessions() -> Vec<String> {
    laravel::db::table("sessions")
        .pluck::<String>("payload")
        .await
        .expect("the sessions")
}

/// What a response carries for a browser to read: where it sends it, and its body.
fn whole(response: &TestResponse) -> String {
    format!(
        "{}\n{}",
        response.header("location").unwrap_or_default(),
        response.text()
    )
}

#[laravel::test(app = stored_sessions)]
async fn no_secret_or_recovery_code_leaves_the_setup(app: Application) {
    let (logs, _guard) = Logs::capture();
    app.travel_to(at(START));
    let user = account(EMAIL).await;
    let done = set_up(&app, EMAIL).await;
    let grouped = done
        .secret
        .as_bytes()
        .chunks(4)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let mut secrets = vec![
        ("the secret".to_owned(), done.secret.clone()),
        ("the grouped secret".to_owned(), grouped),
    ];
    for code in &done.codes {
        secrets.push(("a recovery code".to_owned(), code.clone()));
        secrets.push(("a recovery code without hyphens".to_owned(), code.replace('-', "")));
    }

    // Everything after the answer that showed the codes once.
    let mut after = Vec::new();
    for path in ["/account/two-factor", "/account", "/account/two-factor/confirmation"] {
        after.push(app.get(path).with_cookies_from(&done.shown).await);
    }
    after.push(
        app.get("/account/two-factor/qr.svg")
            .with_cookies_from(&done.shown)
            .await,
    );
    app.travel(30.seconds());
    let pending = first_factor(&app, EMAIL).await;
    after.push(give_code(&app, &pending, "000000").await);
    after.push(give_code(&app, &pending, &done.codes[0]).await);
    let pending = first_factor(&app, EMAIL).await;
    after.push(give_code(&app, &pending, &code_now(&done.secret)).await);
    after.push(app.get("/two-factor-challenge").with_cookies_from(&pending).await);
    after.push(app.get("/account").acting_as(&user).await);

    let stored = laravel::db::table("users")
        .filter(laravel::db::col("id").eq(user.id))
        .pluck::<String>("two_factor_secret")
        .await
        .expect("the column");
    let hashes = laravel::db::table("two_factor_recovery_codes")
        .pluck::<String>("code_hash")
        .await
        .expect("the hashes");
    let stored_sessions = sessions().await;
    assert!(!stored_sessions.is_empty(), "the sessions are stored");
    let log = logs.text();
    for (name, secret) in &secrets {
        assert!(secret.len() >= 20, "{name} is long enough to mean a leak");
        for response in &after {
            assert!(
                !whole(response).contains(secret.as_str()),
                "{name} in a response: {}",
                whole(response)
            );
        }
        for session in &stored_sessions {
            assert!(!session.contains(secret.as_str()), "{name} in a session");
        }
        assert!(!log.contains(secret.as_str()), "{name} in the log");
        assert!(!stored.concat().contains(secret.as_str()), "{name} in the users table");
        assert!(
            !hashes.concat().contains(secret.as_str()),
            "{name} in the stored hashes"
        );
    }
    assert!(
        done.session.text().contains(&secrets[1].1),
        "the setup's page did show the secret"
    );
}

#[laravel::test(app = hosted)]
async fn a_setup_code_sent_with_a_stale_confirmation_is_never_held(app: Application) {
    account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;
    let asked = app.get("/account/two-factor").with_cookies_from(&session).await;
    let confirmed = password_step(&app, &asked).await;
    let started = app.post("/account/two-factor").with_cookies_from(&confirmed).await;
    started.assert_redirect_to("/account/two-factor");
    app.travel(11.minutes());
    let code = "424242";

    let refused = app
        .post("/account/two-factor/confirmation")
        .with_cookies_from(&started)
        .form([("code", code)])
        .await;
    refused.assert_redirect_to("/confirm-password");
    let held = refused
        .session("account_confirm_held_write")
        .expect("the write's place is held");
    assert_eq!(held["data"], json!({}), "the code is held: {held}");
    assert!(!held.to_string().contains(code));
    let back = password_step(&app, &refused).await;
    back.assert_redirect_to("/account/two-factor");

    let (_, held) = crate::support::handed(&app, "/account/two-factor", &back).await;
    assert_eq!(held["url"], "/account/two-factor/confirmation", "{held}");
    assert_eq!(held["retype"], json!(["code"]));
    assert_eq!(held["data"], json!({}));
}

const HELD_WRITE: &str = "account_confirm_held_write";

/// The password, then the code, after `after`; the last answer, which goes back to `page`.
async fn confirm_with_code(app: &Application, after: &TestResponse, page: &str) -> TestResponse {
    let password = password_step(app, after).await;
    password.assert_redirect_to("/confirm-password/two-factor");
    let right = app
        .post("/confirm-password/two-factor")
        .with_cookies_from(&password)
        .form([("code", code_now(SECRET))])
        .await;
    right.assert_redirect_to(page);

    right
}

#[laravel::test(app = hosted)]
async fn a_turn_off_left_for_another_page_is_not_run_by_a_later_confirmation(app: Application) {
    app.travel_to(at(START));
    let user = turned_on(&account(EMAIL).await).await;
    let session = signed_in(&app, EMAIL, &code_at(SECRET, step_now() - 1)).await;

    let refused = app.delete("/account/two-factor").with_cookies_from(&session).await;
    refused.assert_redirect_to("/confirm-password");
    assert!(refused.session(HELD_WRITE).is_some(), "the turn-off is held");
    // The person looks at their account instead of confirming.
    let (elsewhere, _) = crate::support::handed(&app, "/account", &refused).await;
    elsewhere.assert_session_missing(HELD_WRITE);

    // Later they only open the page and confirm.
    let asked = app.get("/account/two-factor").with_cookies_from(&elsewhere).await;
    asked.assert_redirect_to("/confirm-password");
    let right = confirm_with_code(&app, &asked, "/account/two-factor").await;
    let (_, held) = crate::support::handed(&app, "/account/two-factor", &right).await;
    assert_eq!(
        held,
        Value::Null,
        "the abandoned turn-off is handed to the page: {held}"
    );
    assert!(
        User::find_or_fail(user.id).await.expect("the account").has_two_factor(),
        "two-factor sign-in is still on"
    );
}

#[laravel::test(app = hosted)]
async fn a_turn_off_is_dropped_when_the_gated_page_is_asked_for_again(app: Application) {
    app.travel_to(at(START));
    turned_on(&account(EMAIL).await).await;
    let session = signed_in(&app, EMAIL, &code_at(SECRET, step_now() - 1)).await;

    let refused = app.delete("/account/two-factor").with_cookies_from(&session).await;
    assert!(refused.session(HELD_WRITE).is_some(), "the turn-off is held");
    // A request that is no page view (a prefetch of the gated page) asks for the confirmation too.
    let asked = app
        .get("/account/two-factor")
        .header("purpose", "prefetch")
        .with_cookies_from(&refused)
        .await;
    asked.assert_redirect_to("/confirm-password");
    asked.assert_session_missing(HELD_WRITE);

    let right = confirm_with_code(&app, &asked, "/account/two-factor").await;
    let (_, held) = crate::support::handed(&app, "/account/two-factor", &right).await;
    assert_eq!(
        held,
        Value::Null,
        "the abandoned turn-off is handed to the page: {held}"
    );
}
