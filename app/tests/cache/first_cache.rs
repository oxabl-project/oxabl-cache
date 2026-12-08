//! A tenant admin creates a cache from the caches page and becomes its first owner: the cache is
//! created with a placeholder key, the admin takes the owner's scopes and signs in again, and the
//! first owner's key replaces the placeholder. Self-hosted the routes are at the root; hosted, an
//! organization's.

use app::models::{Membership, Organization, Role, User};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

use crate::pages::{inertia_version, member_session, serve};
use crate::recorded::{Recorded, context};

const TOKEN: &str = "oxs_member_session_of_the_tenant_admin";
/// The key the browser made and dropped for the new cache.
const PLACEHOLDER: &str = "0707070707070707070707070707070707070707070707070707070707070707";
const OWNER_KEY: &str = "5d2b8a9c4e1f30716b2a9d8c7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c0d9e8f";
const OWNER_SCOPES: [&str; 3] = ["read", "write:personal", "cache:admin"];

fn by_member(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {TOKEN}"))
}

fn me_as(tenant_admin: bool) -> Recorded {
    Recorded::load("me.200").with_body(|body| body["tenant_admin"] = json!(tenant_admin))
}

fn principal() -> String {
    Recorded::load("me.200").body.expect("a body")["principal"]
        .as_str()
        .expect("a principal")
        .to_owned()
}

/// The id of the cache the recording created.
fn created_id() -> String {
    Recorded::load("cache_create.201").body.expect("a body")["id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

fn hosted() -> Application {
    app::testing::configure().with_env("HOSTED", "true").create()
}

async fn creates(app: &Application, path: &str, session: Value, name: &str) -> TestResponse {
    app.post(path)
        .header("x-inertia", "true")
        .header("x-inertia-version", inertia_version(app).await)
        .with_session(session)
        .json(json!({"display_name": name, "owner_key": PLACEHOLDER}))
        .await
}

fn creation_server() -> HttpFake {
    serve(&[
        me_as(true),
        Recorded::load("cache_create.201"),
        Recorded::load("grant_put.204"),
    ])
}

#[laravel::test]
async fn a_tenant_admin_creates_a_cache_takes_the_owners_scopes_and_signs_in_again(app: Application) {
    let http = creation_server();
    let cache = created_id();
    let tenant = context().tenant;

    creates(&app, "/caches", member_session(TOKEN), "  web  ")
        .await
        .assert_status(409)
        .assert_header(
            "x-inertia-location",
            &format!("/sign-in?reason=owner_scope&tenant={tenant}"),
        )
        .assert_session_has(&format!("placeholder_owner_keys.{cache}"), PLACEHOLDER)
        .assert_session_has("member_sign_in_return_to", format!("/caches/{cache}"));

    http.assert_sent(|request| {
        request.method().as_str() == "POST"
            && request.url().ends_with("/v1/tenant/caches")
            && by_member(request)
            && request.data() == json!({"display_name": "web", "owner_keys": [PLACEHOLDER]})
    });
    http.assert_sent(|request| {
        request.method().as_str() == "PUT"
            && request.url().ends_with("/v1/tenant/grants")
            && by_member(request)
            && request.data() == json!({"principal": principal(), "cache": cache, "scopes": OWNER_SCOPES})
    });
    http.assert_sent_count(3);
}

#[laravel::test]
async fn a_member_who_is_not_a_tenant_admin_creates_nothing(app: Application) {
    let http = serve(&[me_as(false), Recorded::load("cache_create.201")]);

    creates(&app, "/caches", member_session(TOKEN), "web")
        .await
        .assert_status(403)
        .assert_session_missing("placeholder_owner_keys");
    http.assert_sent_count(1);
}

#[laravel::test]
async fn the_servers_refusal_of_a_member_is_kept_too(app: Application) {
    // A member whose `me` still says tenant admin, as after a grant was taken away.
    let http = serve(&[me_as(true), Recorded::load("cache_create.403")]);

    creates(&app, "/caches", member_session(TOKEN), "web")
        .await
        .assert_invalid_messages(&[("display_name", "The cache server refused it")])
        .assert_session_missing("placeholder_owner_keys");
    http.assert_sent_count(2);
}

#[laravel::test]
async fn a_taken_name_is_said_on_the_field_and_nothing_is_granted(app: Application) {
    let http = serve(&[me_as(true), Recorded::load("cache_create.409")]);

    creates(&app, "/caches", member_session(TOKEN), "second")
        .await
        .assert_invalid_messages(&[("display_name", "The tenant has a cache of this name.")])
        .assert_session_missing("placeholder_owner_keys");
    http.assert_not_sent(|request| request.url().ends_with("/v1/tenant/grants"));
}

#[laravel::test]
async fn a_name_or_a_key_the_form_refuses_never_reaches_the_server(app: Application) {
    let http = serve(&[]);
    let long = "x".repeat(65);

    for (name, key) in [
        ("", PLACEHOLDER),
        ("   ", PLACEHOLDER),
        (long.as_str(), PLACEHOLDER),
        ("web", "zz"),
    ] {
        app.post("/caches")
            .header("x-inertia", "true")
            .header("x-inertia-version", inertia_version(&app).await)
            .with_session(member_session(TOKEN))
            .json(json!({"display_name": name, "owner_key": key}))
            .await
            .assert_invalid(&["display_name"]);
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn when_the_grant_fails_the_caches_page_offers_it_again(app: Application) {
    let http = client::fake()
        .with(&me_as(true).url(), me_as(true).response())
        .with(
            &Recorded::load("cache_create.201").url(),
            Recorded::load("cache_create.201").response(),
        )
        .with(&Recorded::load("grant_put.204").url(), client::response().status(503))
        .prevent_stray_requests();
    let cache = created_id();

    creates(&app, "/caches", member_session(TOKEN), "web")
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", "/caches")
        .assert_session_has(&format!("placeholder_owner_keys.{cache}"), PLACEHOLDER)
        .assert_session_missing("member_sign_in_return_to");
    http.assert_sent_count(3);
}

fn cache_with_roster(version: u64) -> Recorded {
    Recorded::load("cache.200").with_body(|body| body["roster_version"] = json!(version))
}

/// `me.200` as a tenant admin, whose list holds the recorded cache with no scope and this roster.
fn admin_listing_roster(version: u64) -> Recorded {
    me_as(true).with_body(|body| {
        body["caches"][0]["scopes"] = json!([]);
        body["caches"][0]["roster_version"] = json!(version);
    })
}

#[laravel::test]
async fn a_tenant_admin_takes_the_owners_scopes_on_a_cache_without_a_roster(app: Application) {
    let cache = context().cache;
    let http = serve(&[admin_listing_roster(0), Recorded::load("grant_put.204")]);

    app.post(format!("/caches/{cache}/owner-scope"))
        .header("x-inertia", "true")
        .header("x-inertia-version", inertia_version(&app).await)
        .with_session(member_session(TOKEN))
        .await
        .assert_status(409)
        .assert_header(
            "x-inertia-location",
            &format!("/sign-in?reason=owner_scope&tenant={}", context().tenant),
        )
        .assert_session_has("member_sign_in_return_to", format!("/caches/{cache}"));
    http.assert_sent(|request| {
        request.url().ends_with("/v1/tenant/grants")
            && request.data() == json!({"principal": principal(), "cache": cache, "scopes": OWNER_SCOPES})
    });
}

#[laravel::test]
async fn nobody_takes_the_owners_scopes_on_a_cache_with_a_roster_or_without_tenant_admin(app: Application) {
    let cache = context().cache;
    let with_roster = serve(&[admin_listing_roster(1), Recorded::load("grant_put.204")]);
    app.post(format!("/caches/{cache}/owner-scope"))
        .with_session(member_session(TOKEN))
        .await
        .assert_status(409);
    with_roster.assert_not_sent(|request| request.url().ends_with("/v1/tenant/grants"));

    let member = serve(&[me_as(false), Recorded::load("grant_put.204")]);
    app.post(format!("/caches/{cache}/owner-scope"))
        .with_session(member_session(TOKEN))
        .await
        .assert_status(403);
    member.assert_sent_count(1);

    let unknown = serve(&[admin_listing_roster(0), Recorded::load("grant_put.204")]);
    app.post("/caches/c_00000000000000000000000000/owner-scope")
        .with_session(member_session(TOKEN))
        .await
        .assert_not_found();
    unknown.assert_sent_count(1);
}

/// The owner keys `owner_keys.200` holds: the recording's owner key, then `07…`.
fn owner_keys_server() -> HttpFake {
    let keys = Recorded::load("owner_keys.200");
    let cache = cache_with_roster(0);
    client::fake()
        .with(&cache.url(), cache.response())
        .with(&keys.url(), move |request: &Request| {
            if request.method().as_str() == "PUT" {
                client::response().status(204)
            } else {
                keys.response()
            }
        })
        .prevent_stray_requests()
}

#[laravel::test]
async fn the_first_owners_key_replaces_the_placeholder_the_cache_was_created_with(app: Application) {
    let cache = context().cache;
    let http = owner_keys_server();
    let mut session = member_session(TOKEN);
    session["placeholder_owner_keys"] = json!({ cache.as_str(): PLACEHOLDER });
    let kept: Vec<Value> = Recorded::load("owner_keys.200").body.expect("a body")["owner_keys"]
        .as_array()
        .expect("keys")
        .iter()
        .filter(|key| key.as_str() != Some(PLACEHOLDER))
        .cloned()
        .collect();
    assert_eq!(kept.len(), 1, "the recording holds the placeholder and one other key");

    app.post(format!("/caches/{cache}/owner/owner-keys"))
        .header("accept", "application/json")
        .with_session(session)
        .json(json!({"key": OWNER_KEY}))
        .await
        .assert_status(204)
        .assert_session_missing(&format!("placeholder_owner_keys.{cache}"));

    let mut expected = kept;
    expected.push(json!(OWNER_KEY));
    http.assert_sent(|request| request.method().as_str() == "PUT" && request.data() == json!({"owner_keys": expected}));
}

#[laravel::test(app = hosted)]
async fn hosted_the_routes_are_an_organizations_and_the_root_has_none(app: Application) {
    let ada = create!(User::factory() { email: "ada@example.test" })
        .await
        .expect("an account");
    let organization = create!(Organization {
        public_id: Organization::new_public_id(),
        name: "First Works",
        tenant_id: Some(context().tenant.to_string()),
    })
    .await
    .expect("an organization");
    create!(Membership {
        organization_id: organization.id,
        user_id: ada.id,
        role: Role::Member,
    })
    .await
    .expect("a membership");
    let session = json!({"org_members": {
        organization.public_id.as_str(): {
            "token": TOKEN,
            "tenant": context().tenant,
            "tenant_in_address": context().tenant,
            "expires_at": laravel::now().timestamp().as_second() + 3600,
        },
    }});
    let http = creation_server();
    let cache = created_id();
    let base = organization.path();

    app.post("/caches")
        .acting_as(&ada)
        .with_session(session.clone())
        .json(json!({"display_name": "web", "owner_key": PLACEHOLDER}))
        .await
        .assert_not_found();
    http.assert_nothing_sent();

    app.post(format!("{base}/caches"))
        .acting_as(&ada)
        .header("x-inertia", "true")
        .header("x-inertia-version", inertia_version(&app).await)
        .with_session(session)
        .json(json!({"display_name": "web", "owner_key": PLACEHOLDER}))
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", &format!("{base}/sign-in?reason=owner_scope"))
        .assert_session_has("member_sign_in_return_to", format!("{base}/caches/{cache}"));
    http.assert_sent_count(3);
}
