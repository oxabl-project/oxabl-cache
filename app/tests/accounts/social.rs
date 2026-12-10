//! Social login: sign-up and log-in through a provider, the OAuth checks of the way back, and
//! linking and unlinking a provider on the account page.

use app::models::{SocialAccount, User};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::auth::social::{self, Provider};
use laravel::http::client::{self, FakeResponse};
use laravel::testing::prelude::*;
use laravel::testing::{TestRequest, TestResponse};
use laravel::time::ToSpan;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::support::{PASSWORD, account, handed, hosted, log_in};

const EMAIL: &str = "ada@example.test";
const SUBJECT: &str = "github-subject-42";
const CODE: &str = "a-provider-code-long-enough-to-mean-a-leak";

/// Goes to the provider and comes back, carrying the session along.
async fn through(app: &Application, start: TestRequest, provider: &str) -> TestResponse {
    let left = start.await;
    left.assert_redirect();
    app.get(format!("/auth/{provider}/callback"))
        .with_cookies_from(&left)
        .await
}

async fn bindings() -> Vec<SocialAccount> {
    SocialAccount::query().get().await.expect("the bindings")
}

async fn the_account(email: &str) -> Option<User> {
    User::first_where(User::email.eq(email)).await.expect("a query")
}

/// The error notice that the page after `response` shows.
async fn notice(app: &Application, response: &TestResponse) -> String {
    let location = response.header("location").expect("a redirect");
    let page = app.get(location).with_cookies_from(response).await;
    let inertia = page.assert_inertia();

    inertia
        .page()
        .flash
        .get("notice")
        .and_then(|notice| notice.get("message"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no notice on {location}: {:?}", inertia.page().flash))
        .to_owned()
}

#[laravel::test(app = hosted)]
async fn a_new_person_signs_up_with_a_verified_provider_email(app: Application) {
    let social = social::fake().with(
        Provider::GITHUB,
        social::User::fake(SUBJECT)
            .name("Ada Example")
            .verified_email("Ada@Example.test"),
    );

    let back = through(&app, app.get("/auth/github/redirect"), "github").await;

    social.assert_redirected(Provider::GITHUB);
    back.assert_redirect_to("/account").assert_authenticated();
    let user = the_account(EMAIL).await.expect("a new account");
    assert!(user.email_verified_at.is_some(), "the provider verified it");
    assert!(!user.has_password());
    assert_eq!(user.name, "Ada Example");
    let bound = bindings().await;
    assert_eq!(bound.len(), 1);
    assert_eq!(
        (bound[0].user_id, bound[0].provider.as_str(), bound[0].subject.as_str()),
        (user.id, "github", SUBJECT)
    );
    app.get("/account")
        .with_cookies_from(&back)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("account.has_password", false)
        .equals("providers.1.linked", true);
}

#[laravel::test(app = hosted)]
async fn a_bound_identity_logs_in_to_its_account_whatever_its_email_now(app: Application) {
    let user = account(EMAIL).await;
    laravel::model::create!(SocialAccount {
        user_id: user.id,
        provider: Provider::GITHUB,
        subject: SUBJECT
    })
    .await
    .expect("a binding");
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake(SUBJECT).verified_email("someone.else@example.test"),
    );

    through(&app, app.get("/auth/github/redirect"), "github")
        .await
        .assert_redirect_to("/account")
        .assert_authenticated_as(&user);
    assert!(the_account("someone.else@example.test").await.is_none());
}

#[laravel::test(app = hosted)]
async fn an_email_the_provider_did_not_verify_is_trusted_for_nothing(app: Application) {
    account(EMAIL).await;
    let _social = social::fake()
        .with(Provider::GITHUB, social::User::fake(SUBJECT).unverified_email(EMAIL))
        .with(
            Provider::GOOGLE,
            social::User::fake("google-7").unverified_email("new@example.test"),
        );

    for provider in ["github", "google"] {
        let back = through(&app, app.get(format!("/auth/{provider}/redirect")), provider).await;
        back.assert_redirect_to("/log-in").assert_guest();
        let said = notice(&app, &back).await;
        assert!(said.contains("did not confirm an email address"), "{said}");
    }
    assert!(bindings().await.is_empty());
    assert!(the_account("new@example.test").await.is_none());
}

#[laravel::test(app = hosted)]
async fn an_existing_email_is_refused_with_the_way_to_link(app: Application) {
    account(EMAIL).await;
    let _social = social::fake().with(Provider::GITHUB, social::User::fake(SUBJECT).verified_email(EMAIL));

    let back = through(&app, app.get("/auth/github/redirect"), "github").await;

    back.assert_redirect_to("/log-in").assert_guest();
    assert_eq!(
        notice(&app, &back).await,
        format!(
            "An account already uses {EMAIL}. Log in to it with its password, then link GitHub from your account page."
        )
    );
    assert!(bindings().await.is_empty());
}

#[laravel::test(app = hosted)]
async fn a_cancelled_sign_in_goes_back_to_log_in(app: Application) {
    let _social = social::fake().denied(Provider::GOOGLE);

    let back = through(&app, app.get("/auth/google/redirect"), "google").await;

    back.assert_redirect_to("/log-in").assert_guest();
    assert_eq!(notice(&app, &back).await, "You cancelled at Google.");
}

#[laravel::test(app = hosted)]
async fn a_way_back_that_no_start_of_this_session_began_is_refused(app: Application) {
    let _social = social::fake().with(Provider::GITHUB, social::User::fake(SUBJECT).verified_email(EMAIL));

    app.get("/auth/github/callback").await.assert_status(403).assert_guest();
    assert!(the_account(EMAIL).await.is_none());
}

/// The query of the provider's authorization address.
fn query_of(location: &str) -> Vec<(String, String)> {
    let url = laravel::http::client::reqwest::Url::parse(location).expect("an address");
    url.query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

fn get<'a>(query: &'a [(String, String)], name: &str) -> &'a str {
    query
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .unwrap_or_else(|| panic!("no {name} in {query:?}"))
}

fn json(body: Value) -> FakeResponse {
    client::response()
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&body).expect("JSON"))
}

/// GitHub as the real driver calls it: the token endpoint, the profile and the emails.
fn github() -> client::HttpFake {
    client::fake()
        .with(
            "https://github.com/login/oauth/access_token",
            json(json!({"access_token": "gho_access_token_of_ada", "token_type": "bearer", "scope": "read:user,user:email"})),
        )
        .with("https://api.github.com/user", json(json!({"id": 4242, "login": "ada", "name": "Ada"})))
        .with(
            "https://api.github.com/user/emails",
            json(json!([{"email": EMAIL, "primary": true, "verified": true}])),
        )
        .prevent_stray_requests()
}

#[laravel::test(app = hosted)]
async fn the_way_back_must_carry_the_state_of_its_start(app: Application) {
    let http = github();
    let left = app.get("/auth/github/redirect").await;
    let query = query_of(left.header("location").expect("the provider's address"));
    assert_eq!(get(&query, "state").len(), 40);

    app.get(format!("/auth/github/callback?code={CODE}&state=not-the-state"))
        .with_cookies_from(&left)
        .await
        .assert_status(403)
        .assert_guest();
    // The start is spent: its own state no longer works either.
    app.get(format!(
        "/auth/github/callback?code={CODE}&state={}",
        get(&query, "state")
    ))
    .with_cookies_from(&left)
    .await
    .assert_status(403);
    http.assert_nothing_sent();
    assert!(the_account(EMAIL).await.is_none());
}

#[laravel::test(app = hosted)]
async fn the_code_is_traded_with_the_pkce_verifier_and_stays_out_of_the_page(app: Application) {
    let http = github();
    let left = app.get("/auth/github/redirect").await;
    let location = left.header("location").expect("the provider's address").to_owned();
    assert!(
        location.starts_with("https://github.com/login/oauth/authorize?"),
        "{location}"
    );
    let query = query_of(&location);
    assert_eq!(get(&query, "code_challenge_method"), "S256");
    assert_eq!(get(&query, "client_id"), "github-client");

    let back = app
        .get(format!(
            "/auth/github/callback?code={CODE}&state={}",
            get(&query, "state")
        ))
        .with_cookies_from(&left)
        .await;

    back.assert_redirect_to("/account").assert_authenticated();
    http.assert_sent(|request| {
        let form = request.data();
        let verifier = form["code_verifier"].as_str().unwrap_or_default();
        request.url() == "https://github.com/login/oauth/access_token"
            && form["code"] == CODE
            && form["client_secret"] == "github-secret-value"
            && verifier.len() >= 43
            && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == get(&query, "code_challenge")
    });
    let page = app.get("/account").with_cookies_from(&back).await;
    page.assert_ok();
    assert!(CODE.len() >= 20);
    for secret in [CODE, "gho_access_token_of_ada", get(&query, "state")] {
        page.assert_dont_see(secret);
    }
}

/// Confirms the password of a logged-in account, as the confirmation page does.
async fn confirm(app: &Application, session: &TestResponse) -> TestResponse {
    let confirmed = app
        .post("/confirm-password")
        .with_cookies_from(session)
        .form([("password", PASSWORD)])
        .await;
    confirmed.assert_redirect_to("/account");

    confirmed
}

#[laravel::test(app = hosted)]
async fn linking_waits_for_a_recent_confirmation_and_binds_the_provider(app: Application) {
    let user = account(EMAIL).await;
    let _social = social::fake().with(
        Provider::GITHUB,
        social::User::fake(SUBJECT).verified_email("ada@users.example.test"),
    );
    let session = log_in(&app, EMAIL).await;

    app.post("/account/providers/github")
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/confirm-password");
    assert!(bindings().await.is_empty());

    let confirmed = confirm(&app, &session).await;
    let back = through(
        &app,
        app.post("/account/providers/github").with_cookies_from(&confirmed),
        "github",
    )
    .await;

    back.assert_redirect_to("/account")
        .assert_session_has("status", "GitHub is linked. You can log in with it.");
    let bound = bindings().await;
    assert_eq!(
        (bound.len(), bound[0].user_id, bound[0].subject.as_str()),
        (1, user.id, SUBJECT)
    );

    let unlinked = app.delete("/account/providers/github").with_cookies_from(&back).await;
    unlinked
        .assert_redirect_to("/account")
        .assert_session_has("status", "GitHub is unlinked.");
    assert!(bindings().await.is_empty());
}

#[laravel::test(app = hosted)]
async fn a_confirmation_lasts_ten_minutes(app: Application) {
    account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;
    let confirmed = confirm(&app, &session).await;

    app.travel(9.minutes());
    app.delete("/account/providers/github")
        .with_cookies_from(&confirmed)
        .await
        .assert_status(404);

    app.travel(2.minutes());
    app.delete("/account/providers/github")
        .with_cookies_from(&confirmed)
        .await
        .assert_redirect_to("/confirm-password");
}

#[laravel::test(app = hosted)]
async fn a_wrong_password_confirms_nothing(app: Application) {
    account(EMAIL).await;
    let session = log_in(&app, EMAIL).await;

    let refused = app
        .post("/confirm-password")
        .with_cookies_from(&session)
        .form([("password", "not the password")])
        .await;

    refused.assert_invalid(&["password"]);
    app.post("/account/providers/github")
        .with_cookies_from(&refused)
        .await
        .assert_redirect_to("/confirm-password");
}

#[laravel::test(app = hosted)]
async fn an_identity_bound_to_another_account_is_not_linked(app: Application) {
    let other = account("grace@example.test").await;
    laravel::model::create!(SocialAccount {
        user_id: other.id,
        provider: Provider::GITHUB,
        subject: SUBJECT
    })
    .await
    .expect("a binding");
    let user = account(EMAIL).await;
    let _social = social::fake().with(Provider::GITHUB, social::User::fake(SUBJECT));
    let confirmed = confirm(&app, &log_in(&app, EMAIL).await).await;

    let back = through(
        &app,
        app.post("/account/providers/github").with_cookies_from(&confirmed),
        "github",
    )
    .await;

    back.assert_redirect_to("/account").assert_authenticated_as(&user);
    assert_eq!(
        notice(&app, &back).await,
        "This GitHub account is linked to another account."
    );
    let bound = bindings().await;
    assert_eq!((bound.len(), bound[0].user_id), (1, other.id));
}

/// An account made through GitHub, logged in and confirmed with a fresh GitHub sign-in.
async fn provider_account(app: &Application) -> (User, TestResponse) {
    let user = laravel::model::create!(User::factory().without_password() { email: EMAIL })
        .await
        .expect("an account");
    laravel::model::create!(SocialAccount {
        user_id: user.id,
        provider: Provider::GITHUB,
        subject: SUBJECT
    })
    .await
    .expect("a binding");
    let session = through(app, app.get("/auth/github/redirect"), "github").await;
    session.assert_authenticated_as(&user);

    app.post("/account/providers/google")
        .with_cookies_from(&session)
        .await
        .assert_redirect_to("/confirm-password");
    app.get("/confirm-password")
        .with_cookies_from(&session)
        .await
        .assert_inertia()
        .equals("has_password", false)
        .equals("providers", json!([{"id": "github", "label": "GitHub"}]));
    let confirmed = through(
        app,
        app.post("/confirm-password/github").with_cookies_from(&session),
        "github",
    )
    .await;
    confirmed.assert_redirect_to("/account");

    (user, confirmed)
}

#[laravel::test(app = hosted)]
async fn the_last_way_to_log_in_cannot_be_unlinked(app: Application) {
    let _social = social::fake()
        .with(Provider::GITHUB, social::User::fake(SUBJECT))
        .with(Provider::GOOGLE, social::User::fake("google-7"));
    let (user, confirmed) = provider_account(&app).await;

    let refused = app
        .delete("/account/providers/github")
        .with_cookies_from(&confirmed)
        .await;
    refused.assert_redirect_to("/account");
    let said = notice(&app, &refused).await;
    assert!(said.starts_with("This is the only way to log in"), "{said}");
    assert_eq!(bindings().await.len(), 1);

    let linked = through(
        &app,
        app.post("/account/providers/google").with_cookies_from(&confirmed),
        "google",
    )
    .await;
    linked.assert_redirect_to("/account");
    assert_eq!(bindings().await.len(), 2);
    app.delete("/account/providers/github")
        .with_cookies_from(&linked)
        .await
        .assert_session_has("status", "GitHub is unlinked.");
    let refused = app.delete("/account/providers/google").with_cookies_from(&linked).await;
    assert!(
        notice(&app, &refused)
            .await
            .starts_with("This is the only way to log in")
    );
    let left: Vec<_> = bindings()
        .await
        .into_iter()
        .map(|bound| (bound.user_id, bound.subject))
        .collect();
    assert_eq!(left, [(user.id, "google-7".to_owned())]);
}

#[laravel::test(app = hosted)]
async fn a_provider_confirms_only_the_account_it_is_bound_to(app: Application) {
    let _social = social::fake().with(Provider::GITHUB, social::User::fake(SUBJECT));
    let (_, confirmed) = provider_account(&app).await;
    app.delete("/account/providers/google")
        .with_cookies_from(&confirmed)
        .await
        .assert_status(404);

    let _other = social::fake().with(Provider::GITHUB, social::User::fake("another-github-person"));
    let stale = confirmed;
    app.travel(11.minutes());
    let refused = through(
        &app,
        app.post("/confirm-password/github").with_cookies_from(&stale),
        "github",
    )
    .await;

    refused.assert_redirect_to("/confirm-password");
    assert_eq!(
        notice(&app, &refused).await,
        "That GitHub account is not linked to yours."
    );
    app.delete("/account/providers/github")
        .with_cookies_from(&refused)
        .await
        .assert_redirect_to("/confirm-password");
}

#[laravel::test(app = hosted)]
async fn an_unlink_sent_with_a_stale_confirmation_happens_after_the_password(app: Application) {
    let user = account(EMAIL).await;
    laravel::model::create!(SocialAccount {
        user_id: user.id,
        provider: Provider::GITHUB,
        subject: SUBJECT
    })
    .await
    .expect("a binding");
    let session = log_in(&app, EMAIL).await;
    let confirmed = confirm(&app, &session).await;
    app.travel(11.minutes());

    let refused = app
        .delete("/account/providers/github")
        .with_cookies_from(&confirmed)
        .await;
    refused.assert_redirect_to("/confirm-password");
    assert_eq!(bindings().await.len(), 1);
    let again = confirm(&app, &refused).await;

    let (view, held) = handed(&app, "/account", &again).await;
    assert_eq!(held["method"], "delete", "{held}");
    assert_eq!(held["url"], "/account/providers/github");
    assert_eq!(held["retype"], serde_json::json!([]));
    app.delete("/account/providers/github")
        .with_cookies_from(&view)
        .await
        .assert_redirect_to("/account")
        .assert_session_has("status", "GitHub is unlinked.");
    assert!(bindings().await.is_empty());
    assert_eq!(handed(&app, "/account", &view).await.1, Value::Null);
}

#[laravel::test(app = hosted)]
async fn a_held_write_ends_with_the_confirmation_window(app: Application) {
    let user = account(EMAIL).await;
    laravel::model::create!(SocialAccount {
        user_id: user.id,
        provider: Provider::GITHUB,
        subject: SUBJECT
    })
    .await
    .expect("a binding");
    let session = log_in(&app, EMAIL).await;

    let refused = app
        .delete("/account/providers/github")
        .with_cookies_from(&session)
        .await;
    refused.assert_redirect_to("/confirm-password");
    app.travel(11.minutes());
    let late = confirm(&app, &refused).await;

    late.assert_session_missing("account_confirm_held_write");
    assert_eq!(handed(&app, "/account", &late).await.1, Value::Null);
    assert_eq!(bindings().await.len(), 1);
}

#[laravel::test(app = hosted)]
async fn a_first_password_sent_with_a_stale_confirmation_is_never_held(app: Application) {
    let _social = social::fake().with(Provider::GITHUB, social::User::fake(SUBJECT));
    let (_, confirmed) = provider_account(&app).await;
    app.travel(11.minutes());
    let password = "a fresh password long enough to mean a leak";

    let refused = app
        .put("/account/password")
        .with_cookies_from(&confirmed)
        .form([("password", password), ("password_confirmation", password)])
        .await;
    refused.assert_redirect_to("/confirm-password");
    let held = refused
        .session("account_confirm_held_write")
        .expect("the write's place is held");
    assert!(
        !held.to_string().contains(password),
        "the session holds the password: {held}"
    );
    let again = through(
        &app,
        app.post("/confirm-password/github").with_cookies_from(&refused),
        "github",
    )
    .await;
    again.assert_redirect_to("/account");

    let (view, held) = handed(&app, "/account", &again).await;
    assert_eq!(held["url"], "/account/password", "{held}");
    assert_eq!(held["data"], json!({}));
    assert_eq!(held["retype"], json!(["password", "password_confirmation"]));
    assert!(!view.text().contains(password));
}
