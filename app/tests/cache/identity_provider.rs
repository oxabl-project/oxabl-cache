//! The hosted identity provider wizard: an organization's owner names a pair, signs in with it
//! once, and the app creates the organization's tenant with that proof through the operator API.

use app::models::{AuditEntry, Membership, Organization, Role, User};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::hosted::Logs;
use crate::recorded::{Recorded, SERVER, context};

/// The app's operator token in these tests. Its secret part is long enough to mean a leak.
const OPERATOR_TOKEN: &str = "oxo_01jx5c3jtx4p3p5bbc9b91pfre_wizardoperatorsecretofthetests";
const ISSUER: &str = "https://idp.test/people";
const CLIENT_ID: &str = "3b9e1f7a-0c2d-4e8f-9a1b-5c6d7e8f9a0b";
const TOKEN_ENDPOINT: &str = "https://token.idp.test/protocol/token";
/// The signature of every test ID token, which no response may carry.
const SIGNATURE: &str = "d2l6YXJkLXRlc3Qtc2lnbmF0dXJlLW9mLXRoZS1pZC10b2tlbg";
const TENANTS: &str = "/admin/v1/tenants";

fn hosted() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .create()
}

/// The hosted service with billing's plans: a default plan and a paid one.
fn hosted_with_plans() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .with_env(
            "BILLING_PLANS",
            json!([
                {"name": "starter", "title": "Starter", "hard_bytes": 1_073_741_824_u64,
                 "egress_bytes": 10_737_418_240_u64, "rate": 10, "burst": 20},
                {"name": "team", "title": "Team", "price": "price_team",
                 "hard_bytes": 53_687_091_200_u64, "egress_bytes": 536_870_912_000_u64, "rate": 50, "burst": 100},
            ])
            .to_string(),
        )
        .create()
}

fn hosted_without_operator_token() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", "")
        .create()
}

struct World {
    owner: User,
    admin: User,
    billing: User,
    member: User,
    organization: Organization,
    /// Another organization of the same owner, also without a tenant.
    second: Organization,
}

async fn account(email: &str) -> User {
    create!(User::factory() { email: email }).await.expect("an account")
}

async fn new_organization(name: &str, tenant: Option<&str>) -> Organization {
    create!(Organization {
        public_id: Organization::new_public_id(),
        name: name,
        tenant_id: tenant.map(str::to_owned),
    })
    .await
    .expect("an organization")
}

async fn join(organization: &Organization, user: &User, role: Role) {
    create!(Membership {
        organization_id: organization.id,
        user_id: user.id,
        role: role,
    })
    .await
    .expect("a membership");
}

impl World {
    async fn new() -> Self {
        let owner = account("owner@example.test").await;
        let admin = account("admin@example.test").await;
        let billing = account("billing@example.test").await;
        let member = account("member@example.test").await;
        let organization = new_organization("Example Works", None).await;
        join(&organization, &owner, Role::Owner).await;
        join(&organization, &admin, Role::Admin).await;
        join(&organization, &billing, Role::Billing).await;
        join(&organization, &member, Role::Member).await;
        let second = new_organization("Second Works", None).await;
        join(&second, &owner, Role::Owner).await;

        Self {
            owner,
            admin,
            billing,
            member,
            organization,
            second,
        }
    }
}

fn path(organization: &Organization, path: &str) -> String {
    format!("{}{path}", organization.path())
}

/// A session in which `user` confirmed the password just now.
fn confirmed(user: &User) -> Value {
    json!({"account_confirmed": {"user_id": user.id, "at": laravel::now().timestamp().as_second()}})
}

/// An ID token as the identity provider would sign it for the wizard's client id. The app never
/// checks its signature: the server does.
fn wizard_token(nonce: &str, extra: Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256","typ":"JWT"}"#);
    let mut claims = json!({
        "iss": ISSUER, "aud": CLIENT_ID, "sub": "owner-subject", "nonce": nonce,
        "iat": laravel::now().timestamp().as_second(), "jti": "a-token-id",
        "name": "Ada Owner", "email": "owner@example.test",
        "groups": ["/oxabl-readers", "/oxabl-admins"],
        "realm_access": {"roles": ["reader"]},
    });
    for (name, value) in extra.as_object().expect("an object") {
        claims[name] = value.clone();
    }
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).expect("JSON"));

    format!("{header}.{claims}.{SIGNATURE}")
}

/// Names the pair as the owner, after a recent confirmation.
async fn pair(app: &Application, world: &World, organization: &Organization, issuer: &str) -> TestResponse {
    let response = app
        .post(path(organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .form([("issuer", issuer), ("client_id", CLIENT_ID)])
        .await;
    response.assert_session_has("idp_wizard_sign_in.issuer", issuer);

    response
}

/// Starts the test sign-in as the browser does, once it has read the discovery document.
async fn start(app: &Application, world: &World, after: &TestResponse) -> (TestResponse, String, String) {
    let started = app
        .post(path(&world.organization, "/identity-provider/start"))
        .acting_as(&world.owner)
        .with_cookies_from(after)
        .json(json!({"token_endpoint": TOKEN_ENDPOINT}))
        .await;
    started.assert_ok();
    let body = started.json();

    (
        started,
        body["state"].as_str().expect("a state").to_owned(),
        body["nonce"].as_str().expect("a nonce").to_owned(),
    )
}

/// The test sign-in came back with its ID token: the proof waits for the owner's word.
async fn proven(app: &Application, world: &World, issuer: &str, extra: Value) -> (TestResponse, String) {
    let paired = pair(app, world, &world.organization, issuer).await;
    let (started, state, nonce) = start(app, world, &paired).await;
    let token = wizard_token(&nonce, extra);
    let back = app
        .post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;
    back.assert_ok()
        .assert_exact_json(json!({"location": path(&world.organization, "/identity-provider")}));

    (back, token)
}

async fn confirm(app: &Application, world: &World, after: &TestResponse, body: Value) -> TestResponse {
    app.post(path(&world.organization, "/identity-provider/tenant"))
        .acting_as(&world.owner)
        .with_cookies_from(after)
        .json(body)
        .await
}

/// The wizard page as the owner sees it after `after`.
async fn page(app: &Application, world: &World, after: &TestResponse) -> TestResponse {
    let page = app
        .get(path(&world.organization, "/identity-provider"))
        .acting_as(&world.owner)
        .with_cookies_from(after)
        .await;
    page.assert_ok();

    page
}

/// The wizard page after `after` in `organization`, and the notice the action left for it.
async fn said(
    app: &Application,
    world: &World,
    organization: &Organization,
    after: &TestResponse,
) -> (TestResponse, String) {
    let shown = app
        .get(path(organization, "/identity-provider"))
        .acting_as(&world.owner)
        .with_cookies_from(after)
        .await;
    shown.assert_ok();
    let message = shown
        .assert_inertia()
        .page()
        .flash
        .get("notice")
        .map_or_else(String::new, |notice| {
            notice["message"].as_str().unwrap_or_default().to_owned()
        });

    (shown, message)
}

fn create_tenant(request: &Request) -> bool {
    request.method().as_str() == "POST" && request.url() == format!("{SERVER}{TENANTS}")
}

fn by_operator(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {OPERATOR_TOKEN}"))
}

/// A fake server whose tenant creation gives `answer`, and that refuses any other call.
fn tenants(answer: impl Into<client::FakeHandler>) -> HttpFake {
    client::fake()
        .with(&format!("{SERVER}{TENANTS}"), answer)
        .prevent_stray_requests()
}

async fn audit_rows(organization: &Organization) -> Vec<AuditEntry> {
    audit_rows_of(organization, "tenant.created").await
}

async fn audit_rows_of(organization: &Organization, action: &str) -> Vec<AuditEntry> {
    AuditEntry::query()
        .filter(AuditEntry::organization_id.eq(organization.id))
        .filter(AuditEntry::action.eq(action))
        .get()
        .await
        .expect("a query")
}

async fn tenant_of(organization: &Organization) -> Option<String> {
    Organization::find_or_fail(organization.id)
        .await
        .expect("the organization")
        .tenant_id
}

fn recorded_tenant() -> String {
    Recorded::load("tenant_create.201").body.expect("a body")["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

#[laravel::test(app = hosted)]
async fn only_the_owner_reaches_the_wizard(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let outsider = account("outsider@example.test").await;

    for user in [&world.admin, &world.billing, &world.member] {
        app.get(path(&world.organization, "/identity-provider"))
            .acting_as(user)
            .with_session(confirmed(user))
            .await
            .assert_status(403);
        app.post(path(&world.organization, "/identity-provider/pair"))
            .acting_as(user)
            .with_session(confirmed(user))
            .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
            .await
            .assert_status(403)
            .assert_session_missing("idp_wizard_sign_in");
        app.post(path(&world.organization, "/identity-provider/tenant"))
            .acting_as(user)
            .with_session(confirmed(user))
            .json(json!({}))
            .await
            .assert_status(403);
    }
    app.get(path(&world.organization, "/identity-provider"))
        .acting_as(&outsider)
        .with_session(confirmed(&outsider))
        .await
        .assert_status(404);
    app.get(path(&world.organization, "/identity-provider"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await
        .assert_ok()
        .assert_inertia()
        .component("IdentityProvider")
        .equals("wizard.step", "pair");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn the_wizard_waits_for_a_recent_reauthentication(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let page = path(&world.organization, "/identity-provider");

    app.get(&page)
        .acting_as(&world.owner)
        .await
        .assert_redirect_to("/confirm-password")
        .assert_session_has("account_confirm_return_to", &page);
    app.post(path(&world.organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
        .await
        .assert_redirect_to("/confirm-password")
        .assert_session_missing("idp_wizard_sign_in");
    app.post(path(&world.organization, "/identity-provider/start"))
        .acting_as(&world.owner)
        .json(json!({"token_endpoint": TOKEN_ENDPOINT}))
        .await
        .assert_status(403);
    // Another account's confirmation does not count.
    app.get(&page)
        .acting_as(&world.owner)
        .with_session(confirmed(&world.admin))
        .await
        .assert_redirect_to("/confirm-password");

    let fresh = app
        .get(&page)
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await;
    fresh.assert_ok();
    app.travel(11.minutes());
    app.get(&page)
        .acting_as(&world.owner)
        .with_cookies_from(&fresh)
        .await
        .assert_redirect_to("/confirm-password");
}

#[laravel::test(app = hosted)]
async fn the_wizard_waits_for_the_second_factor_of_an_owner_who_has_it(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let owner = crate::two_factor::turned_on(&world.owner).await;
    let page = path(&world.organization, "/identity-provider");

    app.get(&page)
        .acting_as(&owner)
        .with_session(confirmed(&owner))
        .await
        .assert_redirect_to("/confirm-password");
    app.post(path(&world.organization, "/identity-provider/tenant"))
        .acting_as(&owner)
        .with_session(confirmed(&owner))
        .form([("client_secret", "")])
        .await
        .assert_redirect_to("/confirm-password");
    http.assert_nothing_sent();

    let both = json!({"account_confirmed": {
        "user_id": owner.id,
        "at": laravel::now().timestamp().as_second(),
        "second_factor": true,
    }});
    app.get(&page)
        .acting_as(&owner)
        .with_session(both)
        .await
        .assert_ok()
        .assert_inertia()
        .component("IdentityProvider");
}

#[laravel::test(app = hosted)]
async fn an_organization_with_a_tenant_shows_its_sign_in_and_takes_no_new_pair(app: Application) {
    let world = World::new().await;
    let ctx = context();
    let provisioned = new_organization("Provisioned Works", Some(ctx.tenant.as_str())).await;
    join(&provisioned, &world.owner, Role::Owner).await;
    let http = Recorded::load("login_config.200").serve();

    app.get(path(&provisioned, "/identity-provider"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self';")
        .assert_inertia()
        .component("IdentityProvider")
        .equals("wizard.step", "done")
        .equals("wizard.tenant", ctx.tenant.as_str())
        .equals(
            "wizard.sign_in",
            json!({
                "issuer": ctx.issuer,
                "client_id": ctx.client_id,
                "device": {"client_id": ctx.client_id, "own": false, "state": "active"},
                "loopback": {"client_id": ctx.client_id, "own": false, "state": "active"},
                "login_table": format!("[login]\nissuer = \"{}\"\nclient_id = \"{}\"\n", ctx.issuer, ctx.client_id),
            }),
        );
    app.post(path(&provisioned, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
        .await
        .assert_session_missing("idp_wizard_sign_in");
    let refused = app
        .post(path(&provisioned, "/identity-provider/tenant"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .json(json!({}))
        .await;
    let (_, message) = said(&app, &world, &provisioned, &refused).await;
    assert_eq!(message, "This organization has its tenant already.");
    http.assert_sent_count(2);
}

#[laravel::test(app = hosted)]
async fn the_issuer_and_the_client_id_are_checked_as_the_server_checks_them(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let refused = [
        ("http://idp.test/people", CLIENT_ID, "issuer", "https address"),
        ("https://idp.test:8443/people", CLIENT_ID, "issuer", "no port"),
        ("https://idp.test:443/people", CLIENT_ID, "issuer", "no port"),
        ("https://idp.test/people?realm=a", CLIENT_ID, "issuer", "no query"),
        ("https://idp.test/people#a", CLIENT_ID, "issuer", "no query"),
        ("https://user@idp.test/people", CLIENT_ID, "issuer", "no user name"),
        (
            "https://login.microsoftonline.com/common/v2.0",
            CLIENT_ID,
            "issuer",
            "name no directory",
        ),
        (
            "https://login.microsoftonline.com/organizations/v2.0",
            CLIENT_ID,
            "issuer",
            "name no directory",
        ),
        (ISSUER, "a client id", "client_id", "printable ASCII"),
        (
            ISSUER,
            "oxabl-cache:t_1xj5c3jtx4p3p5bbc9b91pfreh",
            "client_id",
            "reserved",
        ),
    ];

    for (issuer, client_id, field, message) in refused {
        app.post(path(&world.organization, "/identity-provider/pair"))
            .acting_as(&world.owner)
            .with_session(confirmed(&world.owner))
            .form([("issuer", issuer), ("client_id", client_id)])
            .await
            .assert_invalid_messages(&[(field, message)])
            .assert_session_missing("idp_wizard_sign_in");
    }

    // Both fields at once are both said.
    app.post(path(&world.organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .form([("issuer", "http://idp.test/people"), ("client_id", "a client id")])
        .await
        .assert_invalid(&["issuer", "client_id"]);

    // Auth0's issuer keeps its trailing slash, as tokens carry it.
    pair(&app, &world, &world.organization, "https://example.eu.auth0.com/").await;
    pair(
        &app,
        &world,
        &world.organization,
        "https://login.microsoftonline.com/9b2c4d6e-1f3a-4b5c-8d7e-0f1a2b3c4d5e/v2.0",
    )
    .await;
}

#[laravel::test(app = hosted)]
async fn the_test_sign_in_works_once(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let paired = pair(&app, &world, &world.organization, ISSUER).await;
    let (started, state, nonce) = start(&app, &world, &paired).await;
    started
        .assert_exact_json(json!({
            "state": state, "nonce": nonce, "issuer": ISSUER, "client_id": CLIENT_ID,
            "scopes": ["openid", "profile", "email"],
        }))
        .assert_session_has("idp_wizard_sign_in.token_endpoint_origin", "https://token.idp.test");
    let token = wizard_token(&nonce, json!({}));

    let back = app
        .post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;
    back.assert_ok()
        .assert_session_missing("idp_wizard_sign_in")
        .assert_session_has("idp_wizard_proof.identity.subject", "owner-subject");
    let again = app
        .post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;
    again.assert_status(400);
    assert!(
        again.json()["message"]
            .as_str()
            .expect("a message")
            .contains("No test sign-in")
    );
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn a_test_sign_in_with_another_state_or_nonce_is_refused(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    for (wrong_state, wrong_nonce) in [(true, false), (false, true)] {
        let paired = pair(&app, &world, &world.organization, ISSUER).await;
        let (started, state, nonce) = start(&app, &world, &paired).await;
        let state = if wrong_state { "another-state".to_owned() } else { state };
        let nonce = if wrong_nonce { "another-nonce".to_owned() } else { nonce };

        app.post(path(&world.organization, "/identity-provider/token"))
            .acting_as(&world.owner)
            .with_cookies_from(&started)
            .json(json!({"state": state, "id_token": wizard_token(&nonce, json!({}))}))
            .await
            .assert_status(400)
            .assert_session_missing("idp_wizard_sign_in")
            .assert_session_missing("idp_wizard_proof");
    }
}

#[laravel::test(app = hosted)]
async fn the_test_sign_in_lasts_ten_minutes(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let paired = pair(&app, &world, &world.organization, ISSUER).await;
    let (started, state, nonce) = start(&app, &world, &paired).await;

    // A fresh confirmation, so only the test sign-in's own age counts.
    app.travel(9.minutes());
    let reconfirmed = app
        .post("/confirm-password")
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .form([("password", "password")])
        .await;
    reconfirmed.assert_redirect();
    app.travel(2.minutes());
    let late = app
        .post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&reconfirmed)
        .json(json!({"state": state, "id_token": wizard_token(&nonce, json!({}))}))
        .await;

    late.assert_status(400).assert_session_missing("idp_wizard_proof");
    assert!(
        late.json()["message"]
            .as_str()
            .expect("a message")
            .contains("No test sign-in")
    );
}

#[laravel::test(app = hosted)]
async fn the_test_sign_in_is_bound_to_its_organization_and_its_account(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let paired = pair(&app, &world, &world.organization, ISSUER).await;
    let (started, state, nonce) = start(&app, &world, &paired).await;

    // The same owner's other organization: its page knows nothing of it, and its token route
    // refuses it.
    app.get(path(&world.second, "/identity-provider"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self';")
        .assert_inertia()
        .equals("wizard.step", "pair");
    app.get(path(&world.second, "/sign-in/callback"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self';");
    app.post(path(&world.second, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": wizard_token(&nonce, json!({}))}))
        .await
        .assert_status(400)
        .assert_session_missing("idp_wizard_proof");

    // Another account's pending sign-in, left in the session, is nobody else's.
    let other = json!({
        "account_confirmed": {"user_id": world.owner.id, "at": laravel::now().timestamp().as_second()},
        "idp_wizard_sign_in": {
            "organization": world.organization.public_id, "user_id": world.admin.id,
            "issuer": ISSUER, "client_id": CLIENT_ID, "state": "s".repeat(32), "nonce": "n".repeat(32),
            "token_endpoint_origin": "https://token.idp.test",
            "expires_at": laravel::now().timestamp().as_second() + 300,
        },
    });
    app.get(path(&world.organization, "/sign-in/callback"))
        .acting_as(&world.owner)
        .with_session(other.clone())
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self';");
    app.post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_session(other)
        .json(json!({"state": "s".repeat(32), "id_token": wizard_token(&"n".repeat(32), json!({}))}))
        .await
        .assert_status(400)
        .assert_session_missing("idp_wizard_proof");
}

#[laravel::test(app = hosted)]
async fn the_pages_reach_only_the_issuer_and_the_token_endpoint_the_browser_read(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let paired = pair(&app, &world, &world.organization, ISSUER).await;

    page(&app, &world, &paired)
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;")
        .assert_inertia()
        .equals("wizard.step", "test")
        .equals("wizard.issuer", ISSUER);
    for refused in [
        "http://token.idp.test/token",
        "https://token.idp.test:8443/token",
        "https://user:pass@token.idp.test/token",
        "not an address",
    ] {
        app.post(path(&world.organization, "/identity-provider/start"))
            .acting_as(&world.owner)
            .with_cookies_from(&paired)
            .json(json!({"token_endpoint": refused}))
            .await
            .assert_status(422)
            .assert_session_has("idp_wizard_sign_in.token_endpoint_origin", Value::Null);
    }
    let (started, _state, _nonce) = start(&app, &world, &paired).await;
    let both = "connect-src 'self' https://idp.test https://token.idp.test;";

    page(&app, &world, &started)
        .await
        .assert_header_contains("content-security-policy", both);
    app.get(path(&world.organization, "/sign-in/callback"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", both);
    // Another organization's pages name neither.
    for other in ["/identity-provider", "/sign-in/callback"] {
        app.get(path(&world.second, other))
            .acting_as(&world.owner)
            .with_cookies_from(&started)
            .await
            .assert_header_contains("content-security-policy", "connect-src 'self';");
    }
}

#[laravel::test(app = hosted)]
async fn an_inertia_visit_to_the_test_step_is_a_full_page_load(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let paired = pair(&app, &world, &world.organization, ISSUER).await;
    let page = path(&world.organization, "/identity-provider");

    app.get(&page)
        .acting_as(&world.owner)
        .with_cookies_from(&paired)
        .header("x-inertia", "true")
        .header("x-inertia-version", crate::pages::inertia_version(&app).await)
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", page.as_str());
}

#[laravel::test(app = hosted)]
async fn the_preview_shows_the_identity_and_the_claims_a_policy_can_use(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let (back, token) = proven(&app, &world, ISSUER, json!({})).await;

    let page = page(&app, &world, &back).await;
    page.assert_header_contains("content-security-policy", "connect-src 'self';")
        .assert_inertia()
        .equals("wizard.step", "preview")
        .equals(
            "wizard.identity",
            json!({"name": "Ada Owner", "email": "owner@example.test", "subject": "owner-subject"}),
        )
        .equals("wizard.needs_claim", false)
        .equals(
            "wizard.claims.usable",
            json!([
                {"name": "name", "values": ["Ada Owner"], "is_array": false},
                {"name": "email", "values": ["owner@example.test"], "is_array": false},
                {"name": "groups", "values": ["/oxabl-readers", "/oxabl-admins"], "is_array": true},
            ]),
        )
        .equals("wizard.claims.nested", json!(["realm_access"]));
    for response in [&back, &page] {
        response.assert_dont_see(&token).assert_dont_see(SIGNATURE);
    }
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn confirming_creates_the_tenant_with_the_public_id_and_the_proof(app: Application) {
    let world = World::new().await;
    let created = Recorded::load("tenant_create.201");
    let exchange = Recorded::load("exchange.200");
    let http = client::fake()
        .with(&created.url(), created.response())
        .with(&exchange.url(), exchange.response())
        .prevent_stray_requests();
    let (back, token) = proven(&app, &world, ISSUER, json!({})).await;

    let done = confirm(&app, &world, &back, json!({})).await;

    let tenant = recorded_tenant();
    done.assert_session_missing("idp_wizard_proof")
        .assert_session_missing("idp_wizard_sign_in")
        .assert_session_has(
            &format!("org_members.{}.tenant", world.organization.public_id),
            tenant.as_str(),
        );
    http.assert_sent(|request| {
        create_tenant(request)
            && by_operator(request)
            && request.data()
                == json!({
                    "name": world.organization.public_id,
                    "admin": {"issuer": ISSUER, "client_id": CLIENT_ID, "id_token": token},
                })
    });
    http.assert_sent(|request| {
        exchange.matches(request)
            && request.header("authorization").is_none()
            && request.data() == json!({"tenant": tenant, "id_token": token})
    });
    http.assert_sent_count(2);
    assert_eq!(tenant_of(&world.organization).await.as_deref(), Some(tenant.as_str()));
    let rows = audit_rows(&world.organization).await;
    assert_eq!(rows.len(), 1, "one audit row");
    assert_eq!(
        (rows[0].actor_id, rows[0].target.as_str()),
        (Some(world.owner.id), tenant.as_str())
    );
    assert_eq!(
        rows[0].details,
        json!({
            "issuer": ISSUER, "client_id": CLIENT_ID, "required_claim": null,
            "device_client_id": null, "loopback_client_id": null,
        })
    );
    let (shown, message) = said(&app, &world, &world.organization, &done).await;
    assert_eq!(
        message,
        "The tenant is created. You are its first administrator and signed in to its caches."
    );
    shown.assert_inertia().equals("wizard.step", "done");
    assert!(OPERATOR_TOKEN.len() >= 20 && SIGNATURE.len() >= 20);
    for response in [&back, &done, &shown] {
        response
            .assert_dont_see(OPERATOR_TOKEN)
            .assert_dont_see("wizardoperatorsecretofthetests")
            .assert_dont_see(SIGNATURE);
    }

    // The tenant is stored once: a second confirmation sends nothing.
    let again = confirm(&app, &world, &shown, json!({})).await;
    let (_, message) = said(&app, &world, &world.organization, &again).await;
    assert_eq!(message, "This organization has its tenant already.");
    http.assert_sent_count(2);
    assert_eq!(audit_rows(&world.organization).await.len(), 1);
}

#[laravel::test(app = hosted_with_plans)]
async fn with_plans_the_tenant_is_made_with_the_limits_of_the_organizations_plan(app: Application) {
    let world = World::new().await;
    // A plan chosen before the tenant exists is kept on the organization only.
    laravel::model::update!(Organization::query().filter(Organization::id.eq(world.organization.id)) {
        plan: Some("team".to_owned()),
    })
    .await
    .expect("the plan");
    let created = Recorded::load("tenant_create.201");
    let exchange = Recorded::load("exchange.200");
    let http = client::fake()
        .with(&created.url(), created.response())
        .with(&exchange.url(), exchange.response())
        .prevent_stray_requests();
    let (back, token) = proven(&app, &world, ISSUER, json!({})).await;

    confirm(&app, &world, &back, json!({})).await;

    let limits =
        json!({"hard_bytes": 53_687_091_200_u64, "egress_bytes": 536_870_912_000_u64, "rate": 50, "burst": 100});
    http.assert_sent(|request| {
        create_tenant(request)
            && request.data()
                == json!({
                    "name": world.organization.public_id,
                    "hard_bytes": limits["hard_bytes"],
                    "egress_bytes": limits["egress_bytes"],
                    "rate": limits["rate"],
                    "burst": limits["burst"],
                    "admin": {"issuer": ISSUER, "client_id": CLIENT_ID, "id_token": token},
                })
    });
    let organization = Organization::find_or_fail(world.organization.id)
        .await
        .expect("the organization");
    let stored: Value =
        serde_json::from_str(organization.tenant_limits.as_deref().expect("the limits set")).expect("JSON");
    assert_eq!(stored, limits, "billing knows the tenant has them");
}

#[laravel::test(app = hosted)]
async fn when_the_server_does_not_take_the_proof_as_a_session_the_owner_signs_in_once_more(app: Application) {
    let world = World::new().await;
    let created = Recorded::load("tenant_create.201");
    let http = client::fake()
        .with(&created.url(), created.response())
        .with(
            &format!("{SERVER}/v1/auth/oidc"),
            Recorded::load("exchange.401").response(),
        )
        .prevent_stray_requests();
    let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

    let done = confirm(&app, &world, &back, json!({})).await;
    done.assert_session_missing(&format!("org_members.{}", world.organization.public_id));
    let (_, message) = said(&app, &world, &world.organization, &done).await;
    assert_eq!(
        message,
        "The tenant is created and you are its first administrator. Sign in to its caches once to start a cache \
         session."
    );
    assert_eq!(tenant_of(&world.organization).await, Some(recorded_tenant()));
    http.assert_sent_count(2);
}

#[laravel::test(app = hosted)]
async fn a_timeout_or_a_5xx_sends_the_identical_request_once_more(app: Application) {
    let world = World::new().await;
    let retried = Recorded::load("tenant_create.200");
    let exchange = Recorded::load("exchange.200");
    let http = client::fake()
        .with(&retried.url(), client::sequence().push(503).push(retried.response()))
        .with(&exchange.url(), exchange.response())
        .prevent_stray_requests();
    let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

    confirm(&app, &world, &back, json!({})).await;

    let sent: Vec<Request> = http.sent().into_iter().filter(create_tenant).collect();
    assert_eq!(sent.len(), 2, "one retry");
    assert_eq!(sent[0].body(), sent[1].body(), "the identical request");
    assert_eq!(tenant_of(&world.organization).await, Some(recorded_tenant()));
    assert_eq!(audit_rows(&world.organization).await.len(), 1);
}

#[laravel::test(app = hosted)]
async fn after_two_failures_the_proof_waits_for_the_owner_to_send_it_again(app: Application) {
    let world = World::new().await;
    let http = tenants(client::sequence().push(client::failed_connection()).push(502));
    let (back, token) = proven(&app, &world, ISSUER, json!({})).await;

    let failed = confirm(&app, &world, &back, json!({})).await;

    failed.assert_session_has("idp_wizard_proof.id_token", token.as_str());
    assert_eq!(http.sent().len(), 2, "the request and one retry");
    assert_eq!(tenant_of(&world.organization).await, None);
    assert!(audit_rows(&world.organization).await.is_empty());
    let (shown, message) = said(&app, &world, &world.organization, &failed).await;
    assert!(message.starts_with("The cache server did not answer"), "{message}");
    shown.assert_inertia().equals("wizard.step", "preview");
}

#[laravel::test(app = hosted)]
async fn each_refusal_is_said_in_plain_words_and_leads_back_to_the_test_sign_in(app: Application) {
    let world = World::new().await;
    let refusals = [
        ("tenant_create.403", "did not accept the test sign-in as proof"),
        (
            "tenant_create.409",
            "Another organization uses this issuer and client id",
        ),
    ];

    for (recording, expected) in refusals {
        let refused = Recorded::load(recording);
        let http = refused.serve();
        let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

        let answered = confirm(&app, &world, &back, json!({})).await;

        answered
            .assert_session_missing("idp_wizard_proof")
            .assert_session_has("idp_wizard_sign_in.issuer", ISSUER)
            .assert_session_has("idp_wizard_sign_in.client_id", CLIENT_ID);
        let (shown, message) = said(&app, &world, &world.organization, &answered).await;
        assert!(message.contains(expected), "{recording}: {message}");
        shown.assert_inertia().equals("wizard.step", "test");
        assert_eq!(http.sent().len(), 1, "{recording}: no retry");
        assert_eq!(tenant_of(&world.organization).await, None, "{recording}");
        assert!(audit_rows(&world.organization).await.is_empty(), "{recording}");
    }
}

#[laravel::test(app = hosted)]
async fn a_shared_issuer_needs_the_claim_that_names_the_organization(app: Application) {
    let world = World::new().await;
    let created = Recorded::load("tenant_create.201");
    let http = client::fake()
        .with(&created.url(), created.response())
        .with(
            &format!("{SERVER}/v1/auth/oidc"),
            Recorded::load("exchange.200").response(),
        )
        .prevent_stray_requests();
    let google = "https://accounts.google.com";
    let (back, token) = proven(&app, &world, google, json!({"iss": google, "hd": "example.com"})).await;

    page(&app, &world, &back)
        .await
        .assert_inertia()
        .equals("wizard.needs_claim", true)
        .equals("wizard.organization_claims.0", "hd");
    let unchosen = confirm(&app, &world, &back, json!({})).await;
    unchosen.assert_session_has("idp_wizard_proof.id_token", token.as_str());
    let (shown, message) = said(&app, &world, &world.organization, &unchosen).await;
    assert!(message.contains("Choose the claim"), "{message}");
    let missing = confirm(&app, &world, &shown, json!({"required_claim": "tid"})).await;
    missing.assert_session_has("idp_wizard_proof.id_token", token.as_str());
    http.assert_nothing_sent();

    confirm(&app, &world, &missing, json!({"required_claim": "hd"})).await;
    http.assert_sent(|request| {
        create_tenant(request)
            && request.data()["admin"]["required_claim"] == json!({"claim": "hd", "value": "example.com"})
    });
    let rows = audit_rows(&world.organization).await;
    assert_eq!(
        rows[0].details["required_claim"], "hd",
        "the claim's name, never its value"
    );
}

#[laravel::test(app = hosted)]
async fn an_issuer_the_operator_made_shared_asks_for_the_claim_too(app: Application) {
    let world = World::new().await;
    let http = Recorded::load("tenant_create.400").serve();
    let (back, token) = proven(&app, &world, ISSUER, json!({"hd": "example.com"})).await;

    let answered = confirm(&app, &world, &back, json!({})).await;

    answered
        .assert_session_has("idp_wizard_proof.id_token", token.as_str())
        .assert_session_has("idp_wizard_proof.needs_claim", true);
    page(&app, &world, &answered)
        .await
        .assert_inertia()
        .equals("wizard.needs_claim", true);
    assert_eq!(http.sent().len(), 1);
}

#[laravel::test(app = hosted)]
async fn starting_again_drops_the_test_sign_in_and_the_proof(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

    app.delete(path(&world.organization, "/identity-provider"))
        .acting_as(&world.owner)
        .with_cookies_from(&back)
        .await
        .assert_session_missing("idp_wizard_proof")
        .assert_session_missing("idp_wizard_sign_in");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_without_operator_token)]
async fn without_an_operator_token_the_wizard_says_the_service_is_not_configured(app: Application) {
    let world = World::new().await;
    let http = client::fake().prevent_stray_requests();

    app.get(path(&world.organization, "/identity-provider"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("wizard.step", "not_configured");
    let refused = app
        .post(path(&world.organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
        .await;
    refused.assert_session_missing("idp_wizard_sign_in");
    let (_, message) = said(&app, &world, &world.organization, &refused).await;
    assert!(message.contains("not set up to create tenants"), "{message}");
    // Nothing else breaks.
    app.get(world.organization.path())
        .acting_as(&world.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("can.set_up_sign_in", true);
    http.assert_nothing_sent();
}

/// The recorded tenant list, with the tenant the recording made under `name` instead of the
/// recording's organization.
fn listing(recording: &str, name: &str) -> Recorded {
    let recorded_name = context().organization;
    Recorded::load(recording).with_body(|body| {
        for tenant in body["tenants"].as_array_mut().expect("tenants") {
            if tenant["name"] == recorded_name.as_str() {
                tenant["name"] = name.into();
            }
        }
    })
}

/// The server answers the creation with `409 exists`, then the read with `read`.
fn exists_then(read: impl Into<client::FakeHandler>) -> HttpFake {
    let exists = Recorded::load("tenant_create_exists.409");
    client::fake()
        .with(&exists.url(), client::sequence().push(exists.response()).push(read))
        .prevent_stray_requests()
}

fn read_tenants(request: &Request) -> bool {
    request.method().as_str() == "GET" && request.url() == format!("{SERVER}{TENANTS}")
}

#[laravel::test(app = hosted)]
async fn a_tenant_an_earlier_request_made_is_adopted_once(app: Application) {
    let world = World::new().await;
    let name = world.organization.public_id.clone();
    let http = exists_then(listing("tenants_list.200", &name).response());
    let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

    let done = confirm(&app, &world, &back, json!({})).await;

    let tenant = recorded_tenant();
    done.assert_session_missing("idp_wizard_proof")
        .assert_session_missing("idp_wizard_sign_in");
    assert_eq!(tenant_of(&world.organization).await.as_deref(), Some(tenant.as_str()));
    let rows = audit_rows_of(&world.organization, "tenant.adopted").await;
    assert_eq!(rows.len(), 1, "one audit row");
    assert_eq!(
        (rows[0].actor_id, rows[0].target.as_str(), &rows[0].details),
        (Some(world.owner.id), tenant.as_str(), &json!({}))
    );
    assert!(
        audit_rows(&world.organization).await.is_empty(),
        "no creation is recorded"
    );
    assert_eq!(
        http.sent().iter().filter(|request| create_tenant(request)).count(),
        1,
        "no second creation"
    );
    http.assert_sent(|request| read_tenants(request) && by_operator(request));
    http.assert_sent_count(2);
    let (shown, message) = said(&app, &world, &world.organization, &done).await;
    assert!(
        message.starts_with("The cache server already had this organization's tenant"),
        "{message}"
    );
    assert!(message.contains("Sign in to the tenant's caches"), "{message}");
    shown.assert_inertia().equals("wizard.step", "done");
    shown.assert_session_missing(&format!("org_members.{}", world.organization.public_id));
    assert!(OPERATOR_TOKEN.len() >= 20);
    for response in [&back, &done, &shown] {
        response
            .assert_dont_see(OPERATOR_TOKEN)
            .assert_dont_see("wizardoperatorsecretofthetests")
            .assert_dont_see(SIGNATURE);
    }

    // Stored once: a second confirmation sends nothing and writes nothing.
    let again = confirm(&app, &world, &shown, json!({})).await;
    let (_, message) = said(&app, &world, &world.organization, &again).await;
    assert_eq!(message, "This organization has its tenant already.");
    http.assert_sent_count(2);
    assert_eq!(audit_rows_of(&world.organization, "tenant.adopted").await.len(), 1);
}

type Case = (&'static str, client::FakeHandler, &'static str);

/// Each case ends the same way: nothing stored, no audit row, back at the test sign-in with the
/// words of its third part. `cases` gets the organization's public id. The sign-in throttle
/// allows about four cases in one test.
async fn assert_not_adopted(app: &Application, cases: impl FnOnce(&str) -> Vec<Case>) {
    let world = World::new().await;
    for (case, read, expected) in cases(&world.organization.public_id) {
        let http = exists_then(read);
        let (back, _token) = proven(app, &world, ISSUER, json!({})).await;

        let answered = confirm(app, &world, &back, json!({})).await;

        answered
            .assert_session_missing("idp_wizard_proof")
            .assert_session_has("idp_wizard_sign_in.issuer", ISSUER);
        let (shown, message) = said(app, &world, &world.organization, &answered).await;
        assert!(message.contains(expected), "{case}: {message}");
        assert!(!message.contains("oxo_"), "{case}: {message}");
        shown.assert_inertia().equals("wizard.step", "test");
        let reads = http.sent().iter().filter(|request| read_tenants(request)).count();
        assert_eq!(reads, 1, "{case}");
        assert_eq!(tenant_of(&world.organization).await, None, "{case}");
        assert!(audit_rows(&world.organization).await.is_empty(), "{case}");
        let adopted = audit_rows_of(&world.organization, "tenant.adopted").await;
        assert!(adopted.is_empty(), "{case}");
    }
}

const EXISTS_WORDS: &str = "already has a tenant under this organization's name";

#[laravel::test(app = hosted)]
async fn only_an_active_tenant_under_this_organizations_own_name_is_adopted(app: Application) {
    assert_not_adopted(&app, |name| {
        let empty = Recorded::load("tenants_list.200").with_body(|body| body["tenants"] = json!([]));
        let crafted = Organization::new_public_id();

        vec![
            ("not found", empty.response().into(), EXISTS_WORDS),
            (
                "suspended",
                listing("tenants_list_suspended.200", name).response().into(),
                EXISTS_WORDS,
            ),
            (
                "another name, as a crafted answer would give",
                listing("tenants_list.200", &crafted).response().into(),
                EXISTS_WORDS,
            ),
        ]
    })
    .await;
}

#[laravel::test(app = hosted)]
async fn a_read_that_fails_adopts_nothing(app: Application) {
    assert_not_adopted(&app, |_| {
        vec![
            (
                "a refused read",
                Recorded::load("tenants_list.403").response().into(),
                "lacks the scope tenants:read",
            ),
            (
                "a server error",
                client::response().status(500).body("").into(),
                EXISTS_WORDS,
            ),
            (
                "an answer of the wrong shape",
                client::response().status(200).body("{\"tenants\": 7}").into(),
                EXISTS_WORDS,
            ),
        ]
    })
    .await;
}

/// The flows' own client ids of the two-id tests: a native client serves `login` and `join`.
const NATIVE_CLIENT_ID: &str = "0a1b2c3d-native-client-of-the-tests";
const LOOPBACK_CLIENT_ID: &str = "9f8e7d6c-loopback-client-of-the-tests";
/// An installed-app secret typed in the confirm step. Long enough to mean a leak.
const FLOW_SECRET: &str = "fake-flow-client-secret-of-the-wizard-tests";

/// The hosted service, with the sessions in the database, so a test reads every session whole.
fn hosted_with_stored_sessions() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OXABL_OPERATOR_TOKEN", OPERATOR_TOKEN)
        .with_env("SESSION_DRIVER", "database")
        .create()
}

/// Names the pair with the flows' own client ids, as the owner, after a recent confirmation.
async fn pair_with_flows(app: &Application, world: &World, device: &str, loopback: &str) -> TestResponse {
    app.post(path(&world.organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .form([
            ("issuer", ISSUER),
            ("client_id", CLIENT_ID),
            ("device_client_id", device),
            ("loopback_client_id", loopback),
        ])
        .await
}

/// The test sign-in of a pair with both flows' own ids came back: the proof waits.
async fn proven_with_flows(app: &Application, world: &World) -> (TestResponse, String) {
    let paired = pair_with_flows(app, world, NATIVE_CLIENT_ID, LOOPBACK_CLIENT_ID).await;
    let (started, state, nonce) = start(app, world, &paired).await;
    let token = wizard_token(&nonce, json!({}));
    let back = app
        .post(path(&world.organization, "/identity-provider/token"))
        .acting_as(&world.owner)
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;
    back.assert_ok();

    (back, token)
}

/// How many stored sessions hold `text`, and how many there are.
async fn sessions_holding(text: &str) -> (u64, u64) {
    let holding = laravel::db::table("sessions")
        .filter(laravel::db::col("payload").like(format!("%{text}%")))
        .count()
        .await
        .expect("a count");
    let all = laravel::db::table("sessions").count().await.expect("a count");

    (holding, all)
}

#[laravel::test(app = hosted)]
async fn the_pair_takes_the_flows_own_client_ids_checked_as_the_server_checks_them(app: Application) {
    let world = World::new().await;
    let http = tenants(500);

    let paired = pair_with_flows(&app, &world, NATIVE_CLIENT_ID, NATIVE_CLIENT_ID).await;
    paired
        .assert_session_has("idp_wizard_sign_in.flows.device", NATIVE_CLIENT_ID)
        .assert_session_has("idp_wizard_sign_in.flows.loopback", NATIVE_CLIENT_ID);
    page(&app, &world, &paired)
        .await
        .assert_inertia()
        .equals("wizard.step", "test")
        .equals(
            "wizard.flows",
            json!({"device": NATIVE_CLIENT_ID, "loopback": NATIVE_CLIENT_ID}),
        );

    // An id equal to the client id, or left empty, is no own id: the server stores it so too.
    let same = pair_with_flows(&app, &world, CLIENT_ID, "").await;
    same.assert_session_has("idp_wizard_sign_in.flows", json!({"device": null, "loopback": null}));

    let refused = pair_with_flows(&app, &world, "has a space", "oxabl-cache:t_x").await;
    refused
        .assert_invalid(&["device_client_id", "loopback_client_id"])
        .assert_session_missing("idp_wizard_sign_in");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_with_stored_sessions)]
async fn with_two_ids_the_tenant_is_made_with_admin_clients_and_the_secret_is_kept_nowhere(app: Application) {
    let world = World::new().await;
    let created = Recorded::load("tenant_create.201");
    let exchange = Recorded::load("exchange.200");
    let http = client::fake()
        .with(&created.url(), created.response())
        .with(&exchange.url(), exchange.response())
        .prevent_stray_requests();
    let (back, token) = proven_with_flows(&app, &world).await;
    let preview = page(&app, &world, &back).await;
    preview.assert_inertia().equals("wizard.step", "preview").equals(
        "wizard.flows",
        json!({"device": NATIVE_CLIENT_ID, "loopback": LOOPBACK_CLIENT_ID}),
    );

    let (logs, guard) = Logs::capture();
    let done = confirm(
        &app,
        &world,
        &preview,
        json!({"device_client_secret": FLOW_SECRET, "loopback_client_secret": ""}),
    )
    .await;
    let (shown, message) = said(&app, &world, &world.organization, &done).await;
    drop(guard);

    assert_eq!(
        message,
        "The tenant is created. You are its first administrator and signed in to its caches."
    );
    http.assert_sent(|request| {
        create_tenant(request)
            && request.data()
                == json!({
                    "name": world.organization.public_id,
                    "admin": {
                        "issuer": ISSUER, "client_id": CLIENT_ID, "id_token": token,
                        "clients": {
                            "device": {"client_id": NATIVE_CLIENT_ID, "client_secret": FLOW_SECRET},
                            "loopback": {"client_id": LOOPBACK_CLIENT_ID},
                        },
                    },
                })
    });
    let rows = audit_rows(&world.organization).await;
    assert_eq!(
        rows[0].details,
        json!({
            "issuer": ISSUER, "client_id": CLIENT_ID, "required_claim": null,
            "device_client_id": NATIVE_CLIENT_ID, "loopback_client_id": LOOPBACK_CLIENT_ID,
        })
    );
    assert!(FLOW_SECRET.len() >= 20);
    for response in [&back, &preview, &done, &shown] {
        response.assert_dont_see(FLOW_SECRET);
    }
    let (holding, all) = sessions_holding(FLOW_SECRET).await;
    assert!(all >= 1, "the sessions are stored");
    assert_eq!(holding, 0, "no session holds the secret");
    let logged = logs.text();
    assert!(!logged.contains(FLOW_SECRET), "the log holds the secret: {logged}");
    assert!(
        !format!("{:?}", rows[0]).contains(FLOW_SECRET),
        "the audit row holds the secret"
    );
}

#[laravel::test(app = hosted_with_stored_sessions)]
async fn a_secret_the_server_would_refuse_is_never_sent_nor_kept(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let (back, _token) = proven_with_flows(&app, &world).await;
    let bad = "fake flow secret with spaces of the tests";
    let (logs, guard) = Logs::capture();

    let refused = confirm(&app, &world, &back, json!({"device_client_secret": bad})).await;
    let (_, message) = said(&app, &world, &world.organization, &refused).await;

    assert_eq!(
        message,
        "A client secret is 1 to 256 printable ASCII characters, without spaces. Nothing was sent: type the secrets again."
    );
    refused.assert_dont_see(bad);
    // A failed validation of an Inertia visit flashes the input as old input, never a secret.
    let version = crate::pages::inertia_version(&app).await;
    app.post(path(&world.organization, "/identity-provider/tenant"))
        .acting_as(&world.owner)
        .with_cookies_from(&refused)
        .json(json!({"required_claim": "c".repeat(200), "device_client_secret": FLOW_SECRET}))
        .header("x-inertia", "true")
        .header("accept", "text/html, application/xhtml+xml")
        .header("x-requested-with", "XMLHttpRequest")
        .header("x-inertia-version", version)
        .await
        .assert_status(302)
        .assert_session_has("_old_input.required_claim", "c".repeat(200));
    drop(guard);
    let logged = logs.text();
    assert!(
        !logged.contains(FLOW_SECRET) && !logged.contains(bad),
        "the log holds a secret: {logged}"
    );
    let (holding, _) = sessions_holding(FLOW_SECRET).await;
    assert_eq!(holding, 0, "no session holds the secret as old input");
    let (holding, all) = sessions_holding("flow secret with spaces").await;
    assert!(all >= 1, "the sessions are stored");
    assert_eq!(holding, 0, "no session holds the secret");
    let (kept, _) = sessions_holding(NATIVE_CLIENT_ID).await;
    assert!(kept >= 1, "the proof with its flow ids waits in the session, readable");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted_with_stored_sessions)]
async fn a_secret_for_a_flow_without_its_own_client_id_is_refused_and_not_flashed(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let (back, _token) = proven(&app, &world, ISSUER, json!({})).await;

    let refused = confirm(&app, &world, &back, json!({"loopback_client_secret": FLOW_SECRET})).await;
    let (shown, message) = said(&app, &world, &world.organization, &refused).await;

    assert_eq!(
        message,
        "A client secret belongs to a flow with its own client id, and this sign-in has none for that flow. Nothing \
         was sent."
    );
    shown.assert_inertia().equals("wizard.step", "preview");
    let (holding, _) = sessions_holding(FLOW_SECRET).await;
    assert_eq!(holding, 0, "no session holds the secret");
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn the_done_step_names_each_flow_and_its_login_table_has_a_flow_key_only_when_it_differs(app: Application) {
    let world = World::new().await;
    let flows = Recorded::load("login_config_flows.200");
    let config = flows.body.clone().expect("a body");
    let secret = config["clients"]["device"]["client_secret"]
        .as_str()
        .expect("the recording holds the device client's secret")
        .to_owned();
    let device = config["clients"]["device"]["client_id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let loopback = config["clients"]["loopback"]["client_id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let provisioned = new_organization("Provisioned Works", Some(&recorded_tenant())).await;
    join(&provisioned, &world.owner, Role::Owner).await;
    let _http = flows.serve();

    let shown = app
        .get(path(&provisioned, "/identity-provider"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await;

    shown
        .assert_ok()
        .assert_inertia()
        .equals("wizard.step", "done")
        .equals(
            "wizard.sign_in.device",
            json!({"client_id": device, "own": true, "state": "pending"}),
        )
        .equals(
            "wizard.sign_in.loopback",
            json!({"client_id": loopback, "own": true, "state": "pending"}),
        )
        .equals(
            "wizard.sign_in.login_table",
            format!(
                "[login]\nissuer = \"{ISSUER}\"\nclient_id = \"{CLIENT_ID}\"\ndevice_client_id = \"{device}\"\nloopback_client_id = \"{loopback}\"\n"
            ),
        );
    assert!(secret.len() >= 20);
    shown.assert_dont_see(&secret);

    // A held id opens nothing, so the file leaves it out; a flow on the client id adds no key.
    let held = flows.clone().with_body(|body| {
        body["clients"]["device"]["state"] = json!("held");
        body["clients"]["loopback"]["client_id"] = json!(CLIENT_ID);
    });
    let _http = held.serve();
    app.get(path(&provisioned, "/identity-provider"))
        .acting_as(&world.owner)
        .with_session(confirmed(&world.owner))
        .await
        .assert_inertia()
        .equals("wizard.sign_in.device.state", "held")
        .equals(
            "wizard.sign_in.login_table",
            format!("[login]\nissuer = \"{ISSUER}\"\nclient_id = \"{CLIENT_ID}\"\n"),
        );
}

/// A session in which `user` confirmed the password eleven minutes ago.
fn stale(user: &User) -> Value {
    json!({"account_confirmed": {"user_id": user.id, "at": laravel::now().timestamp().as_second() - 11 * 60}})
}

/// The password on the session `after` left, for an owner without two-factor sign-in.
async fn confirm_password(app: &Application, user: &User, after: &TestResponse) -> TestResponse {
    app.post("/confirm-password")
        .acting_as(user)
        .with_cookies_from(after)
        .form([("password", "password")])
        .await
}

#[laravel::test(app = hosted)]
async fn a_pair_sent_with_a_stale_confirmation_is_named_after_the_password(app: Application) {
    let world = World::new().await;
    let _http = tenants(500);
    let wizard = path(&world.organization, "/identity-provider");

    let refused = app
        .post(path(&world.organization, "/identity-provider/pair"))
        .acting_as(&world.owner)
        .with_session(stale(&world.owner))
        .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
        .await;
    refused.assert_redirect_to("/confirm-password");
    refused.assert_session_missing("idp_wizard_sign_in");
    let confirmation = confirm_password(&app, &world.owner, &refused).await;
    confirmation.assert_redirect_to(&wizard);

    let shown = crate::hosted::view(&app, &world.owner, &wizard, &confirmation).await;
    let held = crate::hosted::handed(&shown);
    assert_eq!(
        held["url"],
        path(&world.organization, "/identity-provider/pair"),
        "{held}"
    );
    assert_eq!(held["data"], json!({"issuer": ISSUER, "client_id": CLIENT_ID}));
    assert_eq!(held["retype"], json!([]));
    app.post(held["url"].as_str().expect("the write's address"))
        .acting_as(&world.owner)
        .with_cookies_from(&shown)
        .form([("issuer", ISSUER), ("client_id", CLIENT_ID)])
        .await
        .assert_session_has("idp_wizard_sign_in.issuer", ISSUER);
    assert_eq!(
        crate::hosted::handed(&crate::hosted::view(&app, &world.owner, &wizard, &shown).await),
        Value::Null
    );
}

#[laravel::test(app = hosted)]
async fn a_client_secret_is_never_held_and_the_wizard_comes_back_with_the_claim(app: Application) {
    let world = World::new().await;
    let http = tenants(500);
    let wizard = path(&world.organization, "/identity-provider");
    let secret = "fake-device-client-secret-of-the-wizard-tests";
    assert!(secret.len() >= 20);

    let refused = app
        .post(path(&world.organization, "/identity-provider/tenant"))
        .acting_as(&world.owner)
        .with_session(stale(&world.owner))
        .form([("required_claim", "groups"), ("device_client_secret", secret)])
        .await;
    refused.assert_redirect_to("/confirm-password");
    let held = refused
        .session("account_confirm_held_write")
        .expect("the other fields are held");
    assert!(
        !held.to_string().contains(secret),
        "the session holds the client secret: {held}"
    );
    let confirmation = confirm_password(&app, &world.owner, &refused).await;
    confirmation.assert_redirect_to(&wizard);

    let shown = crate::hosted::view(&app, &world.owner, &wizard, &confirmation).await;
    let held = crate::hosted::handed(&shown);
    assert_eq!(held["data"], json!({"required_claim": "groups"}), "{held}");
    assert_eq!(held["retype"], json!(["device_client_secret"]));
    assert!(!shown.text().contains(secret), "the page carries the client secret");
    http.assert_nothing_sent();
}
