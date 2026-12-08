//! The hosted service: each organization's cache session in one browser session, with the tenant
//! taken from the organization and never from the request.

use app::models::{Membership, Organization, Role, User};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::pages::{ISSUED_TOKEN, id_token, serve};
use crate::recorded::{Recorded, SERVER, context};

/// A tenant id that is not the recording's, which a request may name.
const OTHER_TENANT: &str = "t_1xj5c3jtx4p3p5bbc9b91pfreh";
const FIRST_TOKEN: &str = "oxs_cache_session_of_the_first_org";
const SECOND_TOKEN: &str = "oxs_cache_session_of_the_second_org";

fn hosted() -> Application {
    app::testing::configure().with_env("HOSTED", "true").create()
}

struct World {
    ada: User,
    /// The recording's tenant.
    first: Organization,
    /// Another tenant.
    second: Organization,
    /// No tenant yet.
    unset: Organization,
}

async fn organization(owner: &User, name: &str, tenant: Option<&str>) -> Organization {
    organization_as(owner, name, tenant, Role::Member).await
}

async fn organization_as(owner: &User, name: &str, tenant: Option<&str>, role: Role) -> Organization {
    let organization = create!(Organization {
        public_id: Organization::new_public_id(),
        name: name,
        tenant_id: tenant.map(str::to_owned),
    })
    .await
    .expect("an organization");
    create!(Membership {
        organization_id: organization.id,
        user_id: owner.id,
        role,
    })
    .await
    .expect("a membership");

    organization
}

impl World {
    async fn new() -> Self {
        let ada = create!(User::factory() { email: "ada@example.test" })
            .await
            .expect("an account");
        let first = organization(&ada, "First Works", Some(context().tenant.as_str())).await;
        let second = organization(&ada, "Second Works", Some(OTHER_TENANT)).await;
        let unset = organization(&ada, "Unset Works", None).await;

        Self {
            ada,
            first,
            second,
            unset,
        }
    }
}

/// Logs the account in for real, so the browser session carries it from request to request.
async fn log_in(app: &Application, world: &World) -> TestResponse {
    let logged_in = app
        .post("/log-in")
        .form([("email", world.ada.email.as_str()), ("password", "password")])
        .await;
    logged_in.assert_authenticated_as(&world.ada);

    logged_in
}

fn path(organization: &Organization, path: &str) -> String {
    format!("{}{path}", organization.path())
}

fn stored(token: &str, tenant: &str) -> Value {
    json!({
        "token": token,
        "tenant": tenant,
        "tenant_in_address": tenant,
        "expires_at": laravel::now().timestamp().as_second() + 3600,
    })
}

/// A browser session with a cache session in each of the two organizations with a tenant.
fn two_sessions(world: &World) -> Value {
    json!({"org_members": {
        world.first.public_id.as_str(): stored(FIRST_TOKEN, context().tenant.as_str()),
        world.second.public_id.as_str(): stored(SECOND_TOKEN, OTHER_TENANT),
    }})
}

fn bearer(token: &str) -> impl Fn(&Request) -> bool + '_ {
    move |request: &Request| request.has_header("authorization", &format!("Bearer {token}"))
}

#[laravel::test(app = hosted)]
async fn the_sign_in_page_reads_the_organizations_tenant_whatever_the_address_names(app: Application) {
    let world = World::new().await;
    let http = serve(&[Recorded::load("login_config.200")]);

    app.get(path(&world.first, &format!("/sign-in?tenant={OTHER_TENANT}")))
        .acting_as(&world.ada)
        .await
        .assert_ok()
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;")
        .assert_inertia()
        .component("SignIn")
        .equals("state", "ready")
        .equals("tenant", Value::Null)
        .equals("org.id", world.first.public_id.as_str())
        .equals("org.has_tenant", true);
    // The only call names the organization's tenant; a call for another is a stray and refused.
    http.assert_sent_count(1);
}

#[laravel::test(app = hosted)]
async fn a_start_names_the_organizations_tenant_whatever_the_request_names(app: Application) {
    let world = World::new().await;
    let http = serve(&[Recorded::load("login_config.200")]);

    let started = app
        .post(path(&world.first, "/sign-in/start"))
        .acting_as(&world.ada)
        .json(json!({"tenant": OTHER_TENANT}))
        .await;

    started
        .assert_ok()
        .assert_session_has("pending_sign_in.tenant", context().tenant.as_str())
        .assert_session_has("pending_sign_in.tenant_in_address", context().tenant.as_str())
        .assert_session_has("pending_sign_in.organization", world.first.public_id.as_str());
    http.assert_sent_count(1);
}

#[laravel::test(app = hosted)]
async fn an_organization_without_a_tenant_says_its_identity_provider_is_not_set_up(app: Application) {
    let world = World::new().await;
    let http = serve(&[]);

    app.get(path(&world.unset, "/sign-in"))
        .acting_as(&world.ada)
        .await
        .assert_ok()
        .assert_inertia()
        .component("SignIn")
        .equals("state", "no_tenant")
        .equals("org.has_tenant", false);
    app.post(path(&world.unset, "/sign-in/start"))
        .acting_as(&world.ada)
        .json(json!({"tenant": context().tenant}))
        .await
        .assert_status(409)
        .assert_session_missing("pending_sign_in");
    for page in ["/caches", "/settings/sign-in"] {
        app.get(path(&world.unset, page))
            .acting_as(&world.ada)
            .await
            .assert_redirect_to(path(&world.unset, "/sign-in"));
    }
    http.assert_nothing_sent();
}

async fn start(app: &Application, world: &World, organization: &Organization) -> (TestResponse, String, String) {
    let logged_in = log_in(app, world).await;
    let started = app
        .post(path(organization, "/sign-in/start"))
        .with_cookies_from(&logged_in)
        .json(json!({}))
        .await;
    started.assert_ok();
    let body = started.json();

    (
        started,
        body["state"].as_str().expect("a state").to_owned(),
        body["nonce"].as_str().expect("a nonce").to_owned(),
    )
}

#[laravel::test(app = hosted)]
async fn a_sign_in_keeps_the_organizations_own_cache_session(app: Application) {
    let world = World::new().await;
    let exchange = Recorded::load("exchange.200");
    let http = serve(&[Recorded::load("login_config.200"), exchange.clone()]);
    let (started, state, nonce) = start(&app, &world, &world.first).await;
    let token = id_token(&nonce);

    let finished = app
        .post(path(&world.first, "/sign-in/callback"))
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": token}))
        .await;

    let key = format!("org_members.{}", world.first.public_id);
    finished
        .assert_ok()
        .assert_exact_json(json!({"location": path(&world.first, "/caches")}))
        .assert_session_has(&format!("{key}.token"), ISSUED_TOKEN)
        .assert_session_has(&format!("{key}.tenant"), context().tenant.as_str())
        .assert_session_missing("member")
        .assert_session_missing(&format!("org_members.{}", world.second.public_id))
        .assert_authenticated_as(&world.ada);
    http.assert_sent(|request| {
        exchange.matches(request) && request.data() == json!({"tenant": context().tenant, "id_token": token})
    });
}

#[laravel::test(app = hosted)]
async fn a_sign_in_started_for_one_organization_never_finishes_in_another(app: Application) {
    let world = World::new().await;
    let http = serve(&[Recorded::load("login_config.200")]);
    let (started, state, nonce) = start(&app, &world, &world.first).await;

    app.post(path(&world.second, "/sign-in/callback"))
        .with_cookies_from(&started)
        .json(json!({"state": state, "id_token": id_token(&nonce)}))
        .await
        .assert_status(400)
        .assert_session_missing("org_members");
    http.assert_sent_count(1);
}

#[laravel::test(app = hosted)]
async fn another_organizations_callback_page_may_not_reach_the_identity_provider_of_a_sign_in_in_progress(
    app: Application,
) {
    let world = World::new().await;
    let _http = serve(&[Recorded::load("login_config.200")]);
    let (started, _state, _nonce) = start(&app, &world, &world.first).await;

    app.get(path(&world.first, "/sign-in/callback"))
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self' https://idp.test;");
    app.get(path(&world.second, "/sign-in/callback"))
        .with_cookies_from(&started)
        .await
        .assert_header_contains("content-security-policy", "connect-src 'self';")
        .assert_inertia()
        .equals("tenant", Value::Null);
}

#[laravel::test(app = hosted)]
async fn each_organization_uses_only_its_own_cache_session(app: Application) {
    let world = World::new().await;
    let me = Recorded::load("me.200");
    let http = client::fake().with(&me.url(), me.response()).prevent_stray_requests();

    app.get(path(&world.second, "/caches"))
        .acting_as(&world.ada)
        .with_session(two_sessions(&world))
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches")
        .equals("signed_in", true);
    http.assert_sent(bearer(SECOND_TOKEN));
    http.assert_not_sent(bearer(FIRST_TOKEN));

    // With only the first organization's session, the second asks for its own sign-in.
    let only_first = json!({"org_members": {
        world.first.public_id.as_str(): stored(FIRST_TOKEN, context().tenant.as_str()),
    }});
    app.get(path(&world.second, "/caches"))
        .acting_as(&world.ada)
        .with_session(only_first)
        .await
        .assert_redirect_to(path(&world.second, "/sign-in"));
    http.assert_sent_count(1);
}

#[laravel::test(app = hosted)]
async fn a_cache_session_for_a_tenant_the_organization_no_longer_has_is_dropped(app: Application) {
    let world = World::new().await;
    let http = serve(&[]);
    let stale = json!({"org_members": {
        world.first.public_id.as_str(): stored(FIRST_TOKEN, OTHER_TENANT),
    }});

    app.get(path(&world.first, "/caches"))
        .acting_as(&world.ada)
        .with_session(stale)
        .await
        .assert_redirect_to(path(&world.first, "/sign-in"))
        .assert_session_missing(&format!("org_members.{}", world.first.public_id));
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn signing_out_of_one_organization_keeps_the_other_and_the_account(app: Application) {
    let world = World::new().await;
    let revoke = Recorded::load("sign_out.204");
    let me = Recorded::load("me.200");
    let http = client::fake()
        .with(&revoke.url(), revoke.response())
        .with(&me.url(), me.response())
        .prevent_stray_requests();
    let logged_in = log_in(&app, &world).await;
    let before = app
        .get(path(&world.first, ""))
        .with_cookies_from(&logged_in)
        .with_session(two_sessions(&world))
        .await;

    let signed_out = app
        .delete(path(&world.first, "/session"))
        .with_cookies_from(&before)
        .await;

    signed_out
        .assert_redirect_to(path(&world.first, "/sign-in?reason=signedout"))
        .assert_authenticated_as(&world.ada)
        .assert_session_missing(&format!("org_members.{}", world.first.public_id))
        .assert_session_has(&format!("org_members.{}.token", world.second.public_id), SECOND_TOKEN);
    let cookie = app.config().session.cookie.clone();
    assert_ne!(
        before.cookie(&cookie),
        signed_out.cookie(&cookie),
        "the session id changes at sign-out"
    );
    http.assert_sent(|request| revoke.matches(request) && bearer(FIRST_TOKEN)(request));
    http.assert_not_sent(|request| revoke.matches(request) && bearer(SECOND_TOKEN)(request));

    app.get(path(&world.second, "/caches"))
        .with_cookies_from(&signed_out)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Caches");
    http.assert_sent(|request| me.matches(request) && bearer(SECOND_TOKEN)(request));
    app.get(path(&world.first, "/caches"))
        .with_cookies_from(&signed_out)
        .await
        .assert_redirect_to(path(&world.first, "/sign-in"));
    app.get("/account").with_cookies_from(&signed_out).await.assert_ok();
}

#[laravel::test(app = hosted)]
async fn a_401_ends_only_that_organizations_cache_session(app: Application) {
    let world = World::new().await;
    let _http = serve(&[Recorded::load("me.401")]);

    let logged_in = log_in(&app, &world).await;
    let refused = app
        .get(path(&world.first, "/caches"))
        .with_cookies_from(&logged_in)
        .with_session(two_sessions(&world))
        .await;

    refused
        .assert_redirect_to(path(&world.first, "/sign-in?reason=expired"))
        .assert_session_missing(&format!("org_members.{}", world.first.public_id))
        .assert_session_present(&format!("org_members.{}", world.second.public_id))
        .assert_authenticated_as(&world.ada);
}

#[laravel::test(app = hosted)]
async fn logging_out_revokes_every_organizations_cache_session(app: Application) {
    let world = World::new().await;
    let http = client::fake()
        .with(&format!("{SERVER}/v1/auth/session"), client::response().status(204))
        .prevent_stray_requests();
    let logged_in = log_in(&app, &world).await;
    let before = app
        .get("/account")
        .with_cookies_from(&logged_in)
        .with_session(two_sessions(&world))
        .await;

    app.post("/log-out")
        .with_cookies_from(&before)
        .await
        .assert_redirect_to("/log-in")
        .assert_guest()
        .assert_session_missing("org_members");

    http.assert_sent(bearer(FIRST_TOKEN));
    http.assert_sent(bearer(SECOND_TOKEN));
}

#[laravel::test(app = hosted)]
async fn a_removed_member_reaches_none_of_the_organizations_cache_pages(app: Application) {
    let world = World::new().await;
    let http = serve(&[]);
    Membership::query()
        .filter(Membership::organization_id.eq(world.first.id))
        .delete()
        .await
        .expect("a delete");

    for page in ["/caches", "/sign-in", "/settings/sign-in"] {
        app.get(path(&world.first, page))
            .acting_as(&world.ada)
            .with_session(two_sessions(&world))
            .await
            .assert_status(404);
    }
    app.delete(path(&world.first, "/session"))
        .acting_as(&world.ada)
        .with_session(two_sessions(&world))
        .await
        .assert_status(404);
    http.assert_nothing_sent();
}

#[laravel::test(app = hosted)]
async fn the_denied_settings_send_the_sign_in_back_to_the_organizations_own_settings(app: Application) {
    let world = World::new().await;
    let _http = serve(&[Recorded::load("me.200")]);

    app.get(path(&world.first, "/settings/sign-in"))
        .acting_as(&world.ada)
        .with_session(two_sessions(&world))
        .await
        .assert_ok()
        .assert_session_has("member_sign_in_return_to", path(&world.first, "/settings/sign-in"))
        .assert_inertia()
        .component("SignInSettingsDenied")
        .equals("tenant", Value::Null);
}

#[laravel::test(app = hosted)]
async fn a_sign_in_goes_back_to_the_organizations_page_that_asked_for_it_and_to_no_other(app: Application) {
    let world = World::new().await;
    let _http = serve(&[Recorded::load("login_config.200"), Recorded::load("exchange.200")]);
    let page = path(&world.first, &format!("/caches/{}", context().cache));
    let cases = [
        (page.clone(), page.clone()),
        (path(&world.second, "/caches"), path(&world.first, "/caches")),
        ("/account".to_owned(), path(&world.first, "/caches")),
    ];

    for (asked, expected) in cases {
        let (started, state, nonce) = start(&app, &world, &world.first).await;
        app.post(path(&world.first, "/sign-in/callback"))
            .with_cookies_from(&started)
            .with_session(json!({"member_sign_in_return_to": asked, "member_sign_in_reason": "owner_scope"}))
            .json(json!({"state": state, "id_token": id_token(&nonce)}))
            .await
            .assert_ok()
            .assert_exact_json(json!({"location": expected}))
            .assert_session_missing("member_sign_in_return_to")
            .assert_session_missing("member_sign_in_reason");
    }
}

#[laravel::test(app = hosted)]
async fn the_bar_links_the_sign_in_settings_to_a_member_whose_cache_session_is_a_tenant_admins(app: Application) {
    let world = World::new().await;
    let admin_exchange = Recorded::load("exchange.200").with_body(|body| {
        body["grants"]
            .as_array_mut()
            .expect("grants")
            .push(json!({"cache": null, "scopes": ["tenant:admin"]}));
    });
    let cases = [(Recorded::load("exchange.200"), false), (admin_exchange, true)];

    for (exchange, tenant_admin) in cases {
        let http = serve(&[Recorded::load("login_config.200"), exchange]);
        let (started, state, nonce) = start(&app, &world, &world.first).await;
        let finished = app
            .post(path(&world.first, "/sign-in/callback"))
            .with_cookies_from(&started)
            .json(json!({"state": state, "id_token": id_token(&nonce)}))
            .await;
        finished.assert_ok();
        drop(http);

        app.get(path(&world.first, "/members"))
            .with_cookies_from(&finished)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("org.sign_in_settings", tenant_admin);
        // Another organization's bar knows nothing of this cache session.
        app.get(path(&world.second, "/members"))
            .with_cookies_from(&finished)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("org.sign_in_settings", false);
    }
}

#[laravel::test(app = hosted)]
async fn the_bar_links_the_sign_in_settings_to_owners_and_admins_of_an_organization_with_a_tenant_without_a_cache_session(
    app: Application,
) {
    let ada = create!(User::factory() { email: "ada@example.test" })
        .await
        .expect("an account");
    let cases = [
        (Role::Owner, true, true),
        (Role::Admin, true, true),
        (Role::Billing, true, false),
        (Role::Member, true, false),
        (Role::Owner, false, false),
        (Role::Admin, false, false),
    ];
    app.post("/log-in")
        .form([("email", ada.email.as_str()), ("password", "password")])
        .await
        .assert_authenticated_as(&ada);

    for (index, (role, has_tenant, expected)) in cases.into_iter().enumerate() {
        let tenant = format!("t_{index:026}");
        let organization = organization_as(&ada, "Works", has_tenant.then_some(tenant.as_str()), role).await;

        app.get(path(&organization, "/members"))
            .acting_as(&ada)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("org.sign_in_settings", expected);
    }
}
