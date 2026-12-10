//! What the account tests share: a hosted app with Google and GitHub set up, and the forms' fields.

use app::models::User;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

pub const PASSWORD: &str = "correct horse battery";

/// The hosted service, with Google and GitHub set up and Microsoft not.
pub fn hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("GOOGLE_CLIENT_ID", "google-client.example.test")
        .with_env("GOOGLE_CLIENT_SECRET", "google-secret-value")
        .with_env("GITHUB_CLIENT_ID", "github-client")
        .with_env("GITHUB_CLIENT_SECRET", "github-secret-value")
        .with_env("MICROSOFT_CLIENT_ID", "")
        .with_env("MICROSOFT_CLIENT_SECRET", "")
        .with_env("ACCOUNT_ATTEMPTS_PER_MINUTE", "5")
        .create()
}

/// A self-hosted install: the same provider variables, and no accounts.
pub fn self_hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "false")
        .with_env("GITHUB_CLIENT_ID", "github-client")
        .with_env("GITHUB_CLIENT_SECRET", "github-secret-value")
        .create()
}

/// A verified account with [`PASSWORD`].
pub async fn account(email: &str) -> User {
    create!(User::factory() {
        email: email,
        password: PASSWORD,
    })
    .await
    .expect("an account")
}

/// The value of the session cookie, which is the session's id.
pub fn session_id(app: &Application, response: &TestResponse) -> String {
    response.cookie(&app.config().session.cookie).expect("a session cookie")
}

/// Logs in with a password and returns the response that carries the session.
pub async fn log_in(app: &Application, email: &str) -> TestResponse {
    let response = app
        .post("/log-in")
        .form([("email", email), ("password", PASSWORD)])
        .await;
    response.assert_redirect().assert_authenticated();

    response
}

/// The write held during a confirmation that the view of `page` after `after` was handed
/// (`held_write`), or null.
pub async fn handed(app: &Application, page: &str, after: &TestResponse) -> (TestResponse, serde_json::Value) {
    let view = app
        .get(page)
        .with_cookies_from(after)
        .header("accept", "text/html")
        .await;
    view.assert_ok();
    let held = view
        .assert_inertia()
        .prop("held_write")
        .cloned()
        .unwrap_or(serde_json::Value::Null);

    (view, held)
}
