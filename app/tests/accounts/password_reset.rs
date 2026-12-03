//! Password reset by email, and the password change on the account page.

use laravel::auth::ResetPasswordEmail;
use laravel::mail::{self, MailFake};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::Value;

use crate::support::{PASSWORD, account, hosted, log_in};

const EMAIL: &str = "ada@example.test";
const NEW_PASSWORD: &str = "a new and longer password";
const SENT: &str = "If an account has that email, we sent it a link to reset the password. It works for 60 minutes.";

async fn ask_for_a_link(app: &Application, email: &str) -> TestResponse {
    app.post("/forgot-password").form([("email", email)]).await
}

/// The link and the token of the one reset mail.
fn the_mail(mail: &MailFake) -> (String, String) {
    let queued = mail.queued::<ResetPasswordEmail>();
    assert_eq!(queued.len(), 1, "one reset mail");
    let email = queued[0].mailable();
    assert!(email.token.len() >= 20, "a token long enough to mean a leak");

    (email.url.clone(), email.token.clone())
}

/// Opens the link, which keeps the token in the session and leaves for `/reset-password`.
async fn open(app: &Application, link: &str) -> TestResponse {
    let opened = app.get(link).await;
    opened.assert_redirect_to("/reset-password");

    opened
}

async fn set_password(app: &Application, opened: &TestResponse, password: &str) -> TestResponse {
    app.post("/reset-password")
        .with_cookies_from(opened)
        .form([("password", password), ("password_confirmation", password)])
        .await
}

async fn can_log_in(app: &Application, password: &str) -> bool {
    let response = app
        .post("/log-in")
        .form([("email", EMAIL), ("password", password)])
        .await;

    response.session("_auth.web").is_some()
}

#[laravel::test(app = hosted)]
async fn a_reset_sets_the_new_password_once(app: Application) {
    let mail = mail::fake();
    account(EMAIL).await;

    ask_for_a_link(&app, EMAIL)
        .await
        .assert_redirect_to("/forgot-password")
        .assert_session_has("status", SENT);
    let (link, token) = the_mail(&mail);
    assert!(link.contains(&token), "{link}");
    let opened = open(&app, &link).await;

    let form = app.get("/reset-password").with_cookies_from(&opened).await;
    form.assert_ok()
        .assert_dont_see(&token)
        .assert_inertia()
        .component("ResetPassword")
        .equals("state", "ready")
        .equals("email", EMAIL);

    set_password(&app, &opened, NEW_PASSWORD)
        .await
        .assert_redirect_to("/log-in")
        .assert_guest();
    assert!(can_log_in(&app, NEW_PASSWORD).await);
    assert!(!can_log_in(&app, PASSWORD).await);

    let again = open(&app, &link).await;
    app.get("/reset-password")
        .with_cookies_from(&again)
        .await
        .assert_inertia()
        .equals("state", "expired")
        .equals("email", Value::Null);
    set_password(&app, &again, "a third password, refused")
        .await
        .assert_redirect_to("/reset-password");
    assert!(can_log_in(&app, NEW_PASSWORD).await);
}

#[laravel::test(app = hosted)]
async fn an_expired_link_sets_nothing(app: Application) {
    let mail = mail::fake();
    account(EMAIL).await;
    ask_for_a_link(&app, EMAIL).await;
    let (link, _) = the_mail(&mail);
    let opened = open(&app, &link).await;

    app.travel(61.minutes());

    app.get("/reset-password")
        .with_cookies_from(&opened)
        .await
        .assert_inertia()
        .equals("state", "expired");
    set_password(&app, &opened, NEW_PASSWORD)
        .await
        .assert_redirect_to("/reset-password");
    assert!(can_log_in(&app, PASSWORD).await);
}

#[laravel::test(app = hosted)]
async fn a_changed_token_sets_nothing(app: Application) {
    let mail = mail::fake();
    account(EMAIL).await;
    ask_for_a_link(&app, EMAIL).await;
    let (link, token) = the_mail(&mail);
    let opened = open(&app, &link.replace(&token, &format!("{token}x"))).await;

    set_password(&app, &opened, NEW_PASSWORD)
        .await
        .assert_redirect_to("/reset-password");
    assert!(can_log_in(&app, PASSWORD).await);
}

#[laravel::test(app = hosted)]
async fn the_answer_for_an_unknown_email_is_the_answer_for_a_known_one(app: Application) {
    let mail = mail::fake();
    account(EMAIL).await;

    let known = ask_for_a_link(&app, EMAIL).await;
    let unknown = ask_for_a_link(&app, "nobody@example.test").await;

    assert_eq!(known.status(), unknown.status());
    assert_eq!(known.header("location"), unknown.header("location"));
    assert_eq!(known.session("status"), unknown.session("status"));
    assert_eq!(known.session("errors"), unknown.session("errors"));
    for response in [&known, &unknown] {
        app.get("/forgot-password")
            .with_cookies_from(response)
            .await
            .assert_inertia()
            .equals("status", SENT)
            .equals("errors", json!({}));
    }
    assert_eq!(
        mail.queued::<ResetPasswordEmail>().len(),
        1,
        "a mail only for the known one"
    );
}

#[laravel::test(app = hosted)]
async fn a_logged_in_account_changes_its_password_with_the_current_one(app: Application) {
    let _mail = mail::fake();
    account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;

    app.put("/account/password")
        .with_cookies_from(&session)
        .form([
            ("current_password", "not the password"),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_invalid(&["current_password"]);
    app.put("/account/password")
        .with_cookies_from(&session)
        .form([
            ("current_password", PASSWORD),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_redirect_to("/account")
        .assert_session_has("status", "Your password is changed.");
    assert!(can_log_in(&app, NEW_PASSWORD).await);
}
