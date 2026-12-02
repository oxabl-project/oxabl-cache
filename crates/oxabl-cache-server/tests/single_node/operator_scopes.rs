//! Scoped operator tokens: one scope per route group, the unscoped token from `init`
//! everywhere, the routes only an unscoped token reaches, and the delete hold.

use crate::support::fixture::World;
use crate::support::http::Response;
use crate::support::server::{Options, Server, call};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const SCOPES: [&str; 10] = [
    "tenants:read",
    "tenants:write",
    "tenants:admins",
    "tenants:delete",
    "tenant-tokens",
    "scrub",
    "usage",
    "health",
    "tokens",
    "audiences:write",
];
const DAY_SECS: i64 = 24 * 60 * 60;
const HOLD_SECS: i64 = 30 * DAY_SECS;

/// A route, its scope, and a body that the scope's holder sends without a 401 or 403.
struct Route {
    method: &'static str,
    path: String,
    body: Option<Value>,
    scope: &'static str,
}

fn routes(world: &World) -> Vec<Route> {
    let tenant = &world.tenant;
    let route = |method, path: String, body: Option<Value>, scope| Route {
        method,
        path,
        body,
        scope,
    };
    let missing_token = "o_0000000000000000000000";
    vec![
        route("GET", "/admin/v1/tenants".into(), None, "tenants:read"),
        route(
            "GET",
            format!("/admin/v1/tenants/{tenant}"),
            None,
            "tenants:read",
        ),
        route(
            "POST",
            "/admin/v1/tenants".into(),
            Some(json!({"name": "acme", "admin": {
                "issuer": "http://idp.invalid", "client_id": "app", "id_token": "x"}})),
            "tenants:write",
        ),
        route(
            "PATCH",
            format!("/admin/v1/tenants/{tenant}"),
            Some(json!({"status": "active"})),
            "tenants:write",
        ),
        route(
            "PUT",
            format!("/admin/v1/tenants/{tenant}/quota"),
            Some(json!({"rate": 50, "burst": 200})),
            "tenants:write",
        ),
        route(
            "DELETE",
            format!("/admin/v1/tenants/{tenant}"),
            None,
            "tenants:delete",
        ),
        route(
            "POST",
            format!("/admin/v1/tenants/{tenant}/tokens"),
            Some(json!({"name": "admin"})),
            "tenant-tokens",
        ),
        route("GET", "/admin/v1/operator-tokens".into(), None, "tokens"),
        route(
            "POST",
            "/admin/v1/operator-tokens".into(),
            Some(json!({"name": "narrow", "scopes": ["tokens"]})),
            "tokens",
        ),
        route(
            "DELETE",
            format!("/admin/v1/operator-tokens/{missing_token}"),
            None,
            "tokens",
        ),
        route("GET", "/admin/v1/usage?month=2026-01".into(), None, "usage"),
        route(
            "POST",
            format!("/admin/v1/caches/{}/scrub", world.cache),
            None,
            "scrub",
        ),
        route("GET", "/admin/v1/health".into(), None, "health"),
        route(
            "POST",
            "/admin/v1/audiences/release".into(),
            Some(json!({"tenant": tenant, "issuer": "http://idp.invalid",
                        "audience": "app", "skip_reservation": true})),
            "audiences:write",
        ),
    ]
}

fn body_text(response: &Response) -> String {
    String::from_utf8_lossy(&response.body).into_owned()
}

/// A scoped operator token minted with the unscoped one.
fn scoped(server: &Server, scopes: &[&str]) -> String {
    let created = server.admin_call(
        "POST",
        "/admin/v1/operator-tokens",
        Some(&json!({"name": "scoped", "scopes": scopes, "expires_in_days": 400})),
    );
    assert_eq!(created.status, 201, "{}", body_text(&created));
    let mut named: Vec<String> = created.json()["scopes"]
        .as_array()
        .expect("scopes")
        .iter()
        .map(|name| name.as_str().expect("name").to_owned())
        .collect();
    named.sort();
    let mut wanted: Vec<&str> = scopes.to_vec();
    wanted.sort_unstable();
    assert_eq!(named, wanted);
    created.json()["token"].as_str().expect("token").to_owned()
}

/// The token `init` minted, in an operator token listing.
fn bootstrap(listed: &Value) -> Value {
    listed["operator_tokens"]
        .as_array()
        .expect("tokens")
        .iter()
        .find(|token| token["name"] == "bootstrap")
        .cloned()
        .expect("the token from init")
}

fn send(server: &Server, token: &str, route: &Route) -> Response {
    call(
        &server.admin,
        token,
        route.method,
        &route.path,
        route.body.as_ref(),
    )
}

#[test]
fn each_operator_scope_opens_its_own_routes_and_no_other() {
    let world = World::start("operator-scopes", Options::default());
    let server = &world.server;
    let routes = routes(&world);
    for scope in SCOPES {
        let others: Vec<&str> = SCOPES.into_iter().filter(|name| *name != scope).collect();
        let without = scoped(server, &others);
        let with = scoped(server, &[scope]);
        for route in routes.iter().filter(|route| route.scope == scope) {
            let refused = send(server, &without, route);
            assert_eq!(
                refused.status,
                403,
                "{} {} without {scope}: {}",
                route.method,
                route.path,
                body_text(&refused)
            );
            assert_eq!(refused.error_code(), "forbidden");
            let admitted = send(server, &with, route);
            assert!(
                admitted.status != 401 && admitted.status != 403,
                "{} {} with only {scope}: {} {}",
                route.method,
                route.path,
                admitted.status,
                body_text(&admitted)
            );
        }
    }
    for route in &routes {
        let unscoped = send(server, &server.operator, route);
        assert!(
            unscoped.status != 401 && unscoped.status != 403,
            "the unscoped token from init on {} {}: {} {}",
            route.method,
            route.path,
            unscoped.status,
            body_text(&unscoped)
        );
    }
    let listed = server
        .admin_call("GET", "/admin/v1/operator-tokens", None)
        .json();
    assert_eq!(
        bootstrap(&listed)["scopes"],
        Value::Null,
        "the token from init is unscoped"
    );
}

#[test]
fn bare_tenant_creation_and_the_admins_route_need_an_unscoped_token() {
    let world = World::start("operator-unscoped-only", Options::default());
    let server = &world.server;
    let every = scoped(server, &SCOPES);
    let by = |method: &str, path: &str, body: Option<&Value>| {
        call(&server.admin, &every, method, path, body)
    };

    let bare = by(
        "POST",
        "/admin/v1/tenants",
        Some(&json!({"name": "orphan"})),
    );
    assert_eq!(bare.status, 403, "{}", body_text(&bare));
    let listed = server.admin_call("GET", "/admin/v1/tenants", None).json();
    assert!(
        !listed.to_string().contains("orphan"),
        "a refused create leaves no tenant: {listed}"
    );
    let path = format!("/admin/v1/tenants/{}/admins", world.tenant);
    for body in [
        json!({"issuer": "http://idp.invalid", "subject": "someone"}),
        json!({"issuer": "http://idp.invalid", "client_id": "app", "id_token": "x"}),
    ] {
        let refused = by("POST", &path, Some(&body));
        assert_eq!(
            refused.status,
            403,
            "a scoped token, even with tenants:admins, binds no admin: {}",
            body_text(&refused)
        );
    }
    let claim = by(
        "POST",
        "/admin/v1/tenants",
        Some(&json!({"name": "claimed", "admin": {
            "issuer": "http://idp.invalid", "client_id": "app", "id_token": "x",
            "required_claim": {"claim": "hd", "value": "example.com"}}})),
    );
    assert_eq!(
        (claim.status, claim.error_code().as_str()),
        (501, "not_configured"),
        "a required claim needs the claim hash key: {}",
        body_text(&claim)
    );

    let created = server.admin_call("POST", "/admin/v1/tenants", Some(&json!({"name": "bare"})));
    assert_eq!(
        created.status, 201,
        "the unscoped token still creates a bare tenant"
    );
    let id = created.json()["id"].as_str().expect("id").to_owned();
    let read = by("GET", &format!("/admin/v1/tenants/{id}"), None);
    assert_eq!(read.status, 200, "{}", body_text(&read));
    assert_eq!(read.json()["name"], "bare");
    assert_eq!(read.json()["status"], "active");
    assert_eq!(read.json()["suspended_at"], Value::Null);
    let unknown = by(
        "GET",
        "/admin/v1/tenants/t_00000000000000000000000000",
        None,
    );
    assert_eq!(unknown.status, 404);
}

#[test]
fn a_scoped_token_mints_and_revokes_only_within_its_scopes() {
    let world = World::start("operator-token-scopes", Options::default());
    let server = &world.server;
    let tokens = scoped(server, &["tokens", "usage"]);
    let create = |scopes: Option<Value>| {
        let mut body = json!({"name": "minted"});
        if let Some(scopes) = scopes {
            body["scopes"] = scopes;
        }
        call(
            &server.admin,
            &tokens,
            "POST",
            "/admin/v1/operator-tokens",
            Some(&body),
        )
    };
    assert_eq!(create(None).status, 403, "no unscoped token");
    assert_eq!(
        create(Some(json!(["usage", "health"]))).status,
        403,
        "no scope it lacks"
    );
    assert_eq!(create(Some(json!([]))).status, 400, "no empty scope list");
    assert_eq!(
        create(Some(json!(["root"]))).status,
        400,
        "no unknown scope"
    );
    let narrow = create(Some(json!(["usage"])));
    assert_eq!(narrow.status, 201, "{}", body_text(&narrow));

    let listed = server
        .admin_call("GET", "/admin/v1/operator-tokens", None)
        .json();
    let unscoped_id = bootstrap(&listed)["id"].as_str().expect("id").to_owned();
    let revoke = |id: &str| {
        call(
            &server.admin,
            &tokens,
            "DELETE",
            &format!("/admin/v1/operator-tokens/{id}"),
            None,
        )
    };
    assert_eq!(revoke(&unscoped_id).status, 403, "the unscoped token stays");
    let narrow_id = narrow.json()["id"].as_str().expect("id").to_owned();
    assert_eq!(revoke(&narrow_id).status, 204);
}

/// Writes `at`, unix seconds, to the server's clock file. The rename makes the change
/// atomic: libfaketime ends the process when it reads a partly written time.
fn set_clock(file: &Path, at: i64) {
    let output = Command::new("date")
        .args(["-u", "-d", &format!("@{at}"), "+%Y-%m-%d %H:%M:%S"])
        .output()
        .expect("date");
    assert!(output.status.success(), "date failed");
    let next = file.with_extension("next");
    std::fs::write(&next, output.stdout).expect("clock file");
    std::fs::rename(&next, file).expect("clock file");
}

#[test]
fn a_scoped_delete_waits_for_thirty_days_of_suspension_by_the_server_clock() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("operator-delete-hold-clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("clock dir");
    let clock = dir.join("clock");
    let start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let start = i64::try_from(start).expect("seconds");
    set_clock(&clock, start);
    let world = World::start(
        "operator-delete-hold",
        Options {
            clock_file: Some(clock.clone()),
            ..Options::default()
        },
    );
    let server = &world.server;
    let app = scoped(server, &["tenants:read", "tenants:write", "tenants:delete"]);
    let tenant = world.tenant.clone();
    let path = format!("/admin/v1/tenants/{tenant}");
    let by = |method: &str, body: Option<&Value>| call(&server.admin, &app, method, &path, body);
    let status = |name: &str| by("PATCH", Some(&json!({"status": name})));
    let suspended_at = || by("GET", None).json()["suspended_at"].clone();
    let held = |deletable_at: Value, why: &str| {
        let refused = by("DELETE", None);
        assert_eq!(refused.status, 409, "{why}: {}", body_text(&refused));
        assert_eq!(refused.json()["error"]["reason"], "delete_hold", "{why}");
        assert_eq!(
            refused.json()["error"]["deletable_at"],
            deletable_at,
            "{why}"
        );
    };

    held(Value::Null, "an active tenant");
    assert_eq!(status("suspended").json()["suspended_at"], start);
    set_clock(&clock, start + 100);
    status("suspended");
    assert_eq!(suspended_at(), start, "a repeated suspend keeps the time");
    set_clock(&clock, start + HOLD_SECS - 1);
    held(json!(start + HOLD_SECS), "one second before thirty days");

    assert_eq!(
        status("active").json()["suspended_at"],
        Value::Null,
        "a resume clears the time"
    );
    held(Value::Null, "a resumed tenant");
    let again = start + HOLD_SECS + 5;
    set_clock(&clock, again);
    assert_eq!(status("suspended").json()["suspended_at"], again);
    held(
        json!(again + HOLD_SECS),
        "a new suspension restarts the hold",
    );
    set_clock(&clock, again + HOLD_SECS - 1);
    held(
        json!(again + HOLD_SECS),
        "one second before the new hold ends",
    );
    set_clock(&clock, again + HOLD_SECS);
    let deleted = by("DELETE", None);
    assert_eq!(deleted.status, 202, "{}", body_text(&deleted));
    assert_eq!(by("GET", None).status, 404);

    let other = server.create_tenant("other", json!({}));
    let immediate = server.admin_call("DELETE", &format!("/admin/v1/tenants/{other}"), None);
    assert_eq!(
        immediate.status,
        202,
        "an unscoped delete of an active tenant is immediate: {}",
        body_text(&immediate)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
