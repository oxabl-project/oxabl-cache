//! The cache page from the cache server: its panels, the calls a member's scopes allow, and what
//! the page never holds.

use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;

use crate::pages::{answer, member_session, refusal, serve};
use crate::recorded::{Recorded, SERVER, context};

const TOKEN: &str = "oxs_member_session_of_the_page";
const PUBLIC: &str = "https://cache.example.com";

fn by_member(request: &Request) -> bool {
    request.has_header("authorization", &format!("Bearer {TOKEN}"))
}

fn address() -> String {
    format!("/caches/{}", context().cache)
}

fn called(path: &str) -> impl Fn(&Request) -> bool {
    let url = format!("{SERVER}{path}");

    move |request| request.url().starts_with(&url)
}

/// `me.200` for a member who owns the recorded cache, as a tenant admin or not.
fn me_as(tenant_admin: bool, owner: bool) -> Recorded {
    Recorded::load("me.200").with_body(|body| {
        body["tenant_admin"] = serde_json::json!(tenant_admin);
        if owner {
            body["caches"][0]["scopes"] = serde_json::json!(["read", "cache:admin"]);
        }
    })
}

/// The answers of the cache and the tenant's lists, which every call of a tenant admin gets.
fn tenant_answers() -> Vec<Recorded> {
    [
        "cache.200",
        "login_config.200",
        "owner_keys.200",
        "tenant_tokens.200",
        "tenant_users.200",
        "tenant_grants.200",
        "tenant_oidc_issuers.200",
        "tenant_oidc_policies.200",
    ]
    .map(Recorded::load)
    .into()
}

fn owner_answers() -> Vec<Recorded> {
    ["vault.200", "join_requests.200"].map(Recorded::load).into()
}

fn serving(me: Recorded, rest: Vec<Recorded>) -> client::HttpFake {
    let mut all = vec![me];
    all.extend(rest);

    serve(&all)
}

fn public_address() -> Application {
    app::testing::configure()
        .with_env("CACHE_SERVER_PUBLIC_URL", PUBLIC)
        .create()
}

#[laravel::test]
async fn an_owner_who_is_a_tenant_admin_sees_every_panel_in_one_page(app: Application) {
    let mut rest = tenant_answers();
    rest.extend(owner_answers());
    let http = serving(me_as(true, true), rest);
    let ctx = context();
    // The server lists tokens by id, and ids are random: find each by its name.
    let listed = Recorded::load("tenant_tokens.200").body.expect("a body");
    let position = |name: &str| {
        listed["tokens"]
            .as_array()
            .expect("tokens")
            .iter()
            .position(|token| token["name"] == name)
            .expect("the token is listed")
    };
    let (owner, admin) = (position("owner"), position("admin"));

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_dont_see("recorded.id-token.placeholder")
        .assert_inertia()
        .component("Cache")
        .equals("overview.status", "ready")
        .equals("overview.value.server", SERVER)
        .equals("overview.value.tenant", ctx.tenant.as_str())
        .equals("overview.value.id", ctx.cache.as_str())
        .equals("overview.value.display_name", "codebase")
        .equals("overview.value.epoch", 0)
        .equals("overview.value.roster_version", 0)
        .equals("overview.value.dictionary_version", 0)
        .equals("overview.value.store_kind", "fs")
        .equals("overview.value.quota.hard_bytes", 21_474_836_480_u64)
        .equals("owner_keys.status", "ready")
        .has_count("owner_keys.value", 2)
        .equals("owner_keys.value.0.hex", "07".repeat(32))
        .equals("vault.status", "ready")
        .equals("vault.value.version", 1)
        .equals("join_requests.value", 1)
        .has_count("tokens.value", 2)
        .equals(&format!("tokens.value.{owner}.name"), "owner")
        .equals(
            &format!("tokens.value.{owner}.grants"),
            "read, cache:admin on this cache",
        )
        .equals(&format!("tokens.value.{admin}.name"), "admin")
        .equals(&format!("tokens.value.{admin}.grants"), "tenant:admin on every cache")
        .equals("users.value.0.label", "alice")
        .equals("users.value.0.access", "read, write:personal")
        .equals("grants.value.0.principal", "alice")
        .equals("grants.value.0.covers", "this cache")
        .equals("issuers.value.0.issuer", ctx.issuer.as_str())
        .equals("policies.value.0.name", "ci")
        .equals("policies.value.0.grants", "read, write:trusted on this cache");
    http.assert_sent_count(11);
    assert!(
        http.sent()
            .iter()
            .all(|request| by_member(request) || called("/v1/auth/login-config")(request)),
        "every call carries the member's token, but the login configuration"
    );
}

#[laravel::test]
async fn a_member_with_one_scope_makes_only_the_calls_it_allows(app: Application) {
    let http = serving(
        Recorded::load("me.200"),
        vec![Recorded::load("cache.200"), Recorded::load("login_config.200")],
    );

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("overview.status", "ready")
        .equals("owner_keys", serde_json::json!(null))
        .equals("cache_toml", serde_json::json!(null))
        .equals("vault", serde_json::json!(null))
        .equals("join_requests", serde_json::json!(null))
        .equals("tokens", serde_json::json!(null))
        .equals("users", serde_json::json!(null))
        .equals("grants", serde_json::json!(null))
        .equals("issuers", serde_json::json!(null))
        .equals("policies", serde_json::json!(null));
    http.assert_sent_count(3);
    http.assert_not_sent(called("/v1/tenant"));
    http.assert_not_sent(called("/v1/caches/c_1tjkta3zezrf75n3np0tgcdxn1/vault"));
    http.assert_not_sent(called("/v1/caches/c_1tjkta3zezrf75n3np0tgcdxn1/join-requests"));
}

#[laravel::test]
async fn a_tenant_admin_who_does_not_own_the_cache_makes_no_owner_calls(app: Application) {
    let http = serving(me_as(true, false), tenant_answers());

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("tokens.status", "ready")
        .equals("vault", serde_json::json!(null))
        .equals("join_requests", serde_json::json!(null));
    http.assert_sent_count(9);
}

#[laravel::test]
async fn an_owner_who_is_not_a_tenant_admin_makes_no_tenant_calls(app: Application) {
    let http = serving(
        me_as(false, true),
        [
            vec![Recorded::load("cache.200"), Recorded::load("login_config.200")],
            owner_answers(),
        ]
        .concat(),
    );

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("owner_keys", serde_json::json!(null))
        .equals("vault.status", "ready")
        .equals("join_requests.status", "ready");
    http.assert_sent_count(5);
    http.assert_not_sent(called("/v1/tenant"));
}

#[laravel::test]
async fn a_cache_without_a_vault_is_a_state_and_not_a_failure(app: Application) {
    let _http = serving(
        me_as(false, true),
        vec![
            Recorded::load("cache.200"),
            Recorded::load("login_config.200"),
            Recorded::load("vault.404"),
            Recorded::load("join_requests.200"),
        ],
    );

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("vault.status", "ready")
        .equals("vault.value", serde_json::json!(null));
}

#[laravel::test]
async fn a_failed_panel_carries_its_message_and_the_others_render(app: Application) {
    let mut rest = tenant_answers();
    rest.retain(|recorded| recorded.path != "/v1/tenant/tokens");
    let _http =
        answer_all(&me_as(true, false), &rest).with(&format!("{SERVER}/v1/tenant/tokens"), refusal(500, "internal"));

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("tokens.status", "failed")
        .equals("tokens.message", "the cache server answered 500: internal")
        .equals("users.status", "ready")
        .equals("cache_toml.status", "ready");
}

fn answer_all(me: &Recorded, rest: &[Recorded]) -> client::HttpFake {
    rest.iter()
        .chain(std::iter::once(me))
        .fold(client::fake(), |fake, recorded| {
            fake.with(&recorded.url(), recorded.response())
        })
        .prevent_stray_requests()
}

#[laravel::test]
async fn a_token_or_policy_of_another_cache_is_not_on_the_page(app: Application) {
    let other = "c_00000000000000000000000001";
    let mut rest = tenant_answers();
    for recorded in &mut rest {
        match recorded.path.as_str() {
            "/v1/tenant/tokens" => {
                *recorded = recorded.clone().with_body(|body| {
                    let owner = body["tokens"]
                        .as_array_mut()
                        .and_then(|tokens| tokens.iter_mut().find(|token| token["name"] == "owner"))
                        .expect("the owner token");
                    owner["grants"][0]["cache"] = serde_json::json!(other);
                });
            }
            "/v1/tenant/oidc/policies" => {
                *recorded = recorded.clone().with_body(|body| {
                    body["policies"][0]["grants"][0]["cache"] = serde_json::json!(other);
                });
            }
            "/v1/tenant/grants" => {
                *recorded = recorded.clone().with_body(|body| {
                    body["grants"][0]["cache"] = serde_json::json!(other);
                });
            }
            _ => {}
        }
    }
    let _http = serving(me_as(true, false), rest);

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_dont_see(other)
        .assert_inertia()
        .has_count("tokens.value", 1)
        .equals("tokens.value.0.name", "admin")
        .has_count("policies.value", 0)
        .has_count("grants.value", 0)
        .equals("users.value.0.access", "none");
}

#[laravel::test(app = public_address)]
async fn the_cache_toml_names_the_public_address_and_the_sign_in_pair(app: Application) {
    let _http = serving(me_as(true, false), tenant_answers());
    let ctx = context();
    let keys = Recorded::load("owner_keys.200").body.expect("a body");
    let key = |index: usize| {
        let hex: app::cache::OwnerKey = keys["owner_keys"][index].as_str().expect("hex").parse().expect("a key");
        hex.to_cache_toml()
    };

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("overview.value.server", PUBLIC)
        .equals(
            "cache_toml.value.text",
            format!(
                "server = \"{PUBLIC}\"\ntenant = \"{}\"\ncache = \"{}\"\nowner_keys = [\"{}\", \"{}\"]\nmin_roster_version = 1\n\n[login]\nissuer = \"{}\"\nclient_id = \"{}\"\n",
                ctx.tenant,
                ctx.cache,
                key(0),
                key(1),
                ctx.issuer,
                ctx.client_id,
            ),
        )
        .equals(
            "cache_toml.value.text_without_login",
            format!(
                "server = \"{PUBLIC}\"\ntenant = \"{}\"\ncache = \"{}\"\nowner_keys = [\"{}\", \"{}\"]\nmin_roster_version = 1\n",
                ctx.tenant,
                ctx.cache,
                key(0),
                key(1),
            ),
        )
        .equals("cache_toml.value.min_client", "0.4.0")
        .equals("cache_toml.value.roster_pending", true);
}

#[laravel::test]
async fn the_cache_toml_carries_a_client_id_that_is_not_the_default(app: Application) {
    let mut rest = tenant_answers();
    for recorded in &mut rest {
        if recorded.path.starts_with("/v1/auth/login-config") {
            // A sign-in with no flow ids: the server resolves every flow to its client id.
            *recorded = recorded.clone().with_body(|body| {
                body["client_id"] = serde_json::json!("0b5a1e9c-guid-client");
                for flow in ["browser", "device", "loopback"] {
                    body["clients"][flow]["client_id"] = serde_json::json!("0b5a1e9c-guid-client");
                }
            });
        }
    }
    let _http = serving(me_as(true, false), rest);

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .satisfies("cache_toml.value.text", |text: String| {
            text.ends_with("[login]\nissuer = \"https://idp.test/people\"\nclient_id = \"0b5a1e9c-guid-client\"\n")
        });
}

#[laravel::test]
async fn a_tenant_without_sign_in_gets_a_file_without_a_login_table(app: Application) {
    let mut rest = tenant_answers();
    rest.retain(|recorded| !recorded.path.starts_with("/v1/auth/login-config"));
    rest.push(Recorded::load("login_config.404"));
    let _http = serving(me_as(true, false), rest);

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cache_toml.status", "ready")
        .satisfies("cache_toml.value.text", |text: String| {
            text.contains("min_roster_version = 1\n") && !text.contains("[login]")
        })
        .equals("cache_toml.value.text_without_login", serde_json::json!(null));
}

#[laravel::test]
async fn a_login_configuration_that_cannot_be_read_leaves_the_file_with_its_message(app: Application) {
    let mut rest = tenant_answers();
    rest.retain(|recorded| !recorded.path.starts_with("/v1/auth/login-config"));
    let _http = answer_all(&me_as(true, false), &rest)
        .with(&format!("{SERVER}/v1/auth/login-config*"), refusal(503, "unavailable"));

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cache_toml.status", "failed")
        .equals("cache_toml.message", "the cache server answered 503: unavailable")
        .equals("owner_keys.status", "ready");
}

#[laravel::test]
async fn a_cache_with_no_owner_key_has_no_file(app: Application) {
    let mut rest = tenant_answers();
    for recorded in &mut rest {
        if recorded.path.ends_with("/owner-keys") {
            *recorded = recorded
                .clone()
                .with_body(|body| body["owner_keys"] = serde_json::json!([]));
        }
    }
    let _http = serving(me_as(true, false), rest);

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("cache_toml.value.text", serde_json::json!(null))
        .has_count("owner_keys.value", 0);
}

#[laravel::test]
async fn a_cache_the_server_does_not_show_is_a_404_page(app: Application) {
    let http = serving(
        Recorded::load("me.200"),
        vec![Recorded::load("login_config.200"), cache_answering(404)],
    );

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_not_found()
        .assert_inertia()
        .component("Error")
        .equals("error.status", 404);
    http.assert_not_sent(called("/v1/tenant"));
}

fn cache_answering(status: u16) -> Recorded {
    let mut recorded = Recorded::load("cache.404");
    recorded.status = status;
    recorded.path = format!("/v1/caches/{}", context().cache);

    recorded
}

#[laravel::test]
async fn an_address_that_is_not_a_cache_id_never_reaches_the_server(app: Application) {
    let http = serve(&[]);

    for address in [
        "/caches/not-a-cache",
        "/caches/c_1TJKTA3ZEZRF75N3NP0TGCDXN1",
        "/caches/..%2F..%2Fv1%2Fme",
    ] {
        app.get(address)
            .with_session(member_session(TOKEN))
            .await
            .assert_not_found();
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn a_server_that_cannot_answer_leaves_the_page_with_one_message(app: Application) {
    let http = answer("/v1/me", refusal(503, "unavailable"));

    let page = app.get(address()).with_session(member_session(TOKEN)).await;

    page.assert_ok()
        .assert_inertia()
        .equals("overview.status", "failed")
        .equals("overview.message", "the cache server answered 503: unavailable")
        .equals("tokens", serde_json::json!(null));
    assert!(http.sent().len() <= 3, "only the first step's calls were made");
}

#[laravel::test]
async fn a_401_from_any_call_drops_the_session(app: Application) {
    let tenant = context().tenant;
    let mut rest = tenant_answers();
    rest.retain(|recorded| recorded.path != "/v1/tenant/users");
    let _http = answer_all(&me_as(true, false), &rest)
        .with(&format!("{SERVER}/v1/tenant/users"), refusal(401, "unauthenticated"));

    // An Inertia visit to the page is a full page load before any call, so the browser loads it.
    let refused = app.get(address()).with_session(member_session(TOKEN)).await;

    refused
        .assert_redirect_contains(&format!("tenant={tenant}"))
        .assert_redirect_contains("reason=expired")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_401_on_the_first_call_drops_the_session(app: Application) {
    let _http = serve(&[Recorded::load("me.401")]);

    app.get(address())
        .with_session(member_session(TOKEN))
        .await
        .assert_redirect_contains("reason=expired")
        .assert_session_missing("member");
}

#[laravel::test]
async fn a_guest_goes_to_sign_in_without_a_call(app: Application) {
    let http = serve(&[]);

    app.get(address()).await.assert_redirect_to("/sign-in");
    http.assert_nothing_sent();
}

#[laravel::test]
async fn no_id_token_reaches_the_page(app: Application) {
    let mut rest = tenant_answers();
    rest.extend(owner_answers());
    let _http = serving(me_as(true, true), rest);

    let page = app.get(address()).with_session(member_session(TOKEN)).await;

    page.assert_ok()
        .assert_dont_see("recorded.id-token.placeholder")
        .assert_dont_see("id_token")
        .assert_dont_see(TOKEN);
}

#[laravel::test]
async fn an_owner_vault_pins_the_loopback_client_id_and_the_file_names_each_flows_own_id(app: Application) {
    let flows = Recorded::load("login_config_flows.200").body.expect("a body");
    let secret = flows["clients"]["device"]["client_secret"]
        .as_str()
        .expect("the recording holds the device client's secret")
        .to_owned();
    let (browser, device, loopback) = (
        flows["client_id"].as_str().expect("an id").to_owned(),
        flows["clients"]["device"]["client_id"]
            .as_str()
            .expect("an id")
            .to_owned(),
        flows["clients"]["loopback"]["client_id"]
            .as_str()
            .expect("an id")
            .to_owned(),
    );
    let mut rest = tenant_answers();
    rest.extend(owner_answers());
    for recorded in &mut rest {
        if recorded.path.starts_with("/v1/auth/login-config") {
            *recorded = recorded.clone().with_body(|body| {
                body["client_id"] = flows["client_id"].clone();
                body["clients"] = flows["clients"].clone();
            });
        }
    }
    let _http = serving(me_as(true, true), rest);

    let page = app.get(address()).with_session(member_session(TOKEN)).await;

    page.assert_ok()
        .assert_inertia()
        .equals(
            "sign_in.value",
            serde_json::json!({"issuer": context().issuer, "client_id": loopback}),
        )
        .satisfies("cache_toml.value.text", |text: String| {
            text.ends_with(&format!(
                "client_id = \"{browser}\"\ndevice_client_id = \"{device}\"\nloopback_client_id = \"{loopback}\"\n"
            ))
        });
    assert!(secret.len() >= 20);
    page.assert_dont_see(&secret);
}
