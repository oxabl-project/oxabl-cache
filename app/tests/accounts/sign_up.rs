//! Sign-up with an email and a password, and the verification link.

use app::models::User;
use laravel::auth::VerificationEmail;
use laravel::mail;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

use crate::support::{PASSWORD, account, hosted};

const EMAIL: &str = "ada@example.test";

async fn sign_up(app: &Application, email: &str) -> TestResponse {
    app.post("/sign-up")
        .form([
            ("name", "Ada"),
            ("email", email),
            ("password", PASSWORD),
            ("password_confirmation", PASSWORD),
        ])
        .await
}

/// Signs up and returns the response with its session, and the link the mail carries.
async fn signed_up(app: &Application, mail: &mail::MailFake) -> (TestResponse, String) {
    let response = sign_up(app, EMAIL).await;
    response.assert_redirect_to("/verify-email").assert_authenticated();
    let links = mail.queued::<VerificationEmail>();
    assert_eq!(links.len(), 1, "one verification mail");

    (response, links[0].mailable().url.clone())
}

async fn verified(email: &str) -> bool {
    User::first_where(User::email.eq(email))
        .await
        .expect("a query")
        .expect("the account")
        .email_verified_at
        .is_some()
}

#[laravel::test(app = hosted)]
async fn sign_up_leads_to_a_verified_account(app: Application) {
    let mail = mail::fake();
    let (signed_up, link) = signed_up(&app, &mail).await;

    app.get("/account")
        .with_cookies_from(&signed_up)
        .await
        .assert_redirect_to("/verify-email");
    app.get("/verify-email")
        .with_cookies_from(&signed_up)
        .await
        .assert_ok()
        .assert_inertia()
        .component("VerifyEmail")
        .equals("email", EMAIL);
    assert!(!verified(EMAIL).await);

    app.get(&link)
        .with_cookies_from(&signed_up)
        .await
        .assert_redirect_to("/account");
    assert!(verified(EMAIL).await);
    app.get("/account")
        .with_cookies_from(&signed_up)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Account")
        .equals("logged_in", true)
        .equals("account.email", EMAIL)
        .equals("account.has_password", true);
}

#[laravel::test(app = hosted)]
async fn the_email_is_kept_in_lower_case_and_taken_once(app: Application) {
    let _mail = mail::fake();
    sign_up(&app, "Ada@Example.TEST")
        .await
        .assert_redirect_to("/verify-email");

    let again = app
        .post("/sign-up")
        .form([
            ("name", "Ada again"),
            ("email", "ADA@example.test"),
            ("password", PASSWORD),
            ("password_confirmation", PASSWORD),
        ])
        .await;
    again.assert_invalid(&["email"]).assert_guest();
    assert_eq!(User::query().count().await.expect("a count"), 1);
}

#[laravel::test(app = hosted)]
async fn a_short_password_is_refused(app: Application) {
    app.post("/sign-up")
        .form([
            ("name", "Ada"),
            ("email", EMAIL),
            ("password", "short pass1"),
            ("password_confirmation", "short pass1"),
        ])
        .await
        .assert_invalid(&["password"])
        .assert_guest();
}

#[laravel::test(app = hosted)]
async fn a_changed_link_verifies_nothing(app: Application) {
    let mail = mail::fake();
    let (signed_up, link) = signed_up(&app, &mail).await;
    let (address, signature) = link.split_once("signature=").expect("a signed link");
    let mut changed = signature.to_owned();
    let last = changed.pop().expect("a signature");
    changed.push(if last == 'a' { 'b' } else { 'a' });

    for tampered in [
        format!("{address}signature={changed}"),
        link.replace("/verify-email/", "/verify-email/9"),
    ] {
        app.get(&tampered)
            .with_cookies_from(&signed_up)
            .await
            .assert_redirect_to("/verify-email")
            .assert_session_has(
                "status",
                "That link has expired, was changed, or belongs to another account. Ask for a new one.",
            );
    }
    assert!(!verified(EMAIL).await);
}

#[laravel::test(app = hosted)]
async fn an_expired_link_verifies_nothing(app: Application) {
    let mail = mail::fake();
    let (signed_up, link) = signed_up(&app, &mail).await;

    app.travel(61.minutes());

    app.get(&link)
        .with_cookies_from(&signed_up)
        .await
        .assert_redirect_to("/verify-email");
    assert!(!verified(EMAIL).await);
}

#[laravel::test(app = hosted)]
async fn a_used_link_does_nothing_more(app: Application) {
    let mail = mail::fake();
    let (signed_up, link) = signed_up(&app, &mail).await;
    app.get(&link)
        .with_cookies_from(&signed_up)
        .await
        .assert_redirect_to("/account");
    let first = User::first_where(User::email.eq(EMAIL))
        .await
        .expect("a query")
        .expect("the account")
        .email_verified_at;

    app.travel(5.minutes());
    app.get(&link)
        .with_cookies_from(&signed_up)
        .await
        .assert_redirect_to("/account");

    let second = User::first_where(User::email.eq(EMAIL))
        .await
        .expect("a query")
        .expect("the account")
        .email_verified_at;
    assert_eq!(first, second, "the second visit verified nothing again");
}

#[laravel::test(app = hosted)]
async fn another_accounts_link_verifies_nothing(app: Application) {
    let mail = mail::fake();
    let (_, link) = signed_up(&app, &mail).await;
    let other = create_unverified("grace@example.test").await;

    app.get(&link)
        .acting_as(&other)
        .await
        .assert_redirect_to("/verify-email");
    assert!(!verified(EMAIL).await);
    assert!(!verified("grace@example.test").await);
}

#[laravel::test(app = hosted)]
async fn an_unverified_account_reaches_only_the_verify_page(app: Application) {
    let _mail = mail::fake();
    let user = create_unverified("grace@example.test").await;

    for path in ["/account", "/confirm-password"] {
        app.get(path).acting_as(&user).await.assert_redirect_to("/verify-email");
    }
    app.put("/account")
        .acting_as(&user)
        .form([("name", "Grace")])
        .await
        .assert_redirect_to("/verify-email");
    app.post("/verify-email")
        .acting_as(&user)
        .await
        .assert_redirect_to("/verify-email")
        .assert_session_has("status", "We sent a new link. It works for 60 minutes.");
}

async fn create_unverified(email: &str) -> User {
    laravel::model::create!(User::factory().unverified() {
        email: email,
        password: PASSWORD,
    })
    .await
    .expect("an account")
}

#[laravel::test(app = hosted)]
async fn a_verified_account_gets_no_new_link(app: Application) {
    let mail = mail::fake();
    let user = account("lin@example.test").await;

    app.post("/verify-email")
        .acting_as(&user)
        .await
        .assert_redirect_to("/account");
    mail.assert_nothing_sent();
    assert!(mail.queued::<VerificationEmail>().is_empty());
}
