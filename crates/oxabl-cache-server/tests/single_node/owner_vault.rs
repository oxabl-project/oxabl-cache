//! `GET|PUT|DELETE /v1/caches/{cache}/vault`: a principal's own sealed owner vault, stored
//! opaquely under optimistic versions.

use crate::support::fixture::{World, token};
use crate::support::http::Response;
use crate::support::party::Party;
use crate::support::rows::rows_of;
use crate::support::server::{Client, Options};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::time::Duration;

const AGE: &[u8] = b"age-encryption.org/v1\n";
const LIMIT: usize = 64 * 1024;

fn sealed(fill: u8, len: usize) -> Vec<u8> {
    let mut bytes = AGE.to_vec();
    bytes.resize(len, fill);
    bytes
}

fn owner(world: &World, name: &str) -> Client {
    let created = token(
        &world.admin,
        name,
        &["read", "cache:admin"],
        &[&world.cache],
    );
    world
        .admin
        .with_token(created["token"].as_str().expect("token"))
}

fn put(client: &Client, path: &str, version: u64, blob: &[u8]) -> Response {
    client.json(
        "PUT",
        path,
        Some(&json!({"version": version, "vault": STANDARD.encode(blob)})),
    )
}

fn text(answered: &Response) -> String {
    String::from_utf8_lossy(&answered.body).into_owned()
}

fn stored(answered: &Response) -> (u64, Vec<u8>, i64) {
    assert_eq!(answered.status, 200, "{}", text(answered));
    let body: Value = answered.json();
    (
        body["version"].as_u64().expect("version"),
        STANDARD
            .decode(body["vault"].as_str().expect("vault"))
            .expect("base64"),
        body["updated_at"].as_i64().expect("updated_at"),
    )
}

#[test]
fn a_vault_takes_versions_in_order_and_names_the_current_one_on_a_conflict() {
    let world = World::start("vault-versions", Options::default());
    let path = world.path("/vault");
    let me = owner(&world, "owner");
    assert_eq!(me.json("GET", &path, None).status, 404, "none yet");
    assert_eq!(
        me.json("GET", &path, None).error_code(),
        "not_found",
        "an error envelope"
    );

    let first = sealed(1, 100);
    let filed = put(&me, &path, 1, &first);
    assert_eq!(filed.status, 200, "{}", text(&filed));
    assert_eq!(filed.json()["version"], 1);
    assert!(filed.json()["updated_at"].as_i64().expect("time") > 1_600_000_000);
    assert_eq!(
        filed.header("cache-control"),
        Some("no-store"),
        "a put answer is not cached"
    );
    let newest = sealed(2, 200);
    assert_eq!(put(&me, &path, 2, &newest).status, 200);

    let stale = put(&me, &path, 2, &sealed(3, 300));
    assert_eq!(stale.status, 409, "{}", text(&stale));
    assert_eq!(stale.error_code(), "conflict");
    assert_eq!(stale.json()["error"]["reason"], "vault_version");
    assert!(
        stale.json()["error"]["message"]
            .as_str()
            .expect("message")
            .contains("version 2"),
        "the conflict names the current version: {}",
        text(&stale)
    );
    let skipped = put(&me, &path, 4, &sealed(4, 300));
    assert_eq!(skipped.status, 409, "a skipped version");
    assert!(text(&skipped).contains("version 2"), "{}", text(&skipped));
    assert_eq!(put(&me, &path, 0, &sealed(5, 300)).status, 409, "version 0");

    let read = me.json("GET", &path, None);
    assert_eq!(read.header("cache-control"), Some("no-store"));
    let (version, bytes, updated_at) = stored(&read);
    assert_eq!(version, 2, "the refused puts changed nothing");
    assert_eq!(bytes, newest, "the newest bytes, exactly");
    assert!(updated_at > 1_600_000_000);
    assert_eq!(put(&me, &path, 3, &sealed(6, LIMIT)).status, 200);
}

#[test]
fn a_principal_reaches_only_its_own_vault_and_only_with_cache_admin() {
    let world = World::start("vault-principals", Options::default());
    let path = world.path("/vault");
    let alice = owner(&world, "alice");
    let bob = owner(&world, "bob");
    let alice_vault = sealed(7, 90);
    assert_eq!(put(&alice, &path, 1, &alice_vault).status, 200);

    assert_eq!(
        bob.json("GET", &path, None).status,
        404,
        "another owner of the cache finds no vault"
    );
    assert_eq!(
        bob.json("DELETE", &path, None).status,
        404,
        "and cannot delete Alice's"
    );
    let bob_vault = sealed(8, 91);
    assert_eq!(
        put(&bob, &path, 2, &bob_vault).status,
        409,
        "Bob's versions start at 1, whatever Alice holds"
    );
    assert_eq!(put(&bob, &path, 1, &bob_vault).status, 200);
    assert_eq!(stored(&alice.json("GET", &path, None)).1, alice_vault);
    assert_eq!(stored(&bob.json("GET", &path, None)).1, bob_vault);

    for (name, client) in [
        ("a reader", &world.reader),
        ("a trusted writer", &world.ci),
        ("a personal writer", &world.dev),
        ("the tenant administrator", &world.admin),
    ] {
        assert_eq!(
            client.json("GET", &path, None).status,
            403,
            "{name} reads no vault"
        );
        assert_eq!(
            put(client, &path, 1, &sealed(9, 50)).status,
            403,
            "{name} stores no vault"
        );
        assert_eq!(
            client.json("DELETE", &path, None).status,
            403,
            "{name} deletes no vault"
        );
    }
    let elsewhere = Party::in_new_tenant(&world, "elsewhere");
    let outsider = token(
        &elsewhere.admin,
        "outsider",
        &["read", "cache:admin"],
        &[&elsewhere.cache],
    );
    let outsider = elsewhere
        .admin
        .with_token(outsider["token"].as_str().expect("token"));
    assert_eq!(
        outsider.json("GET", &path, None).status,
        404,
        "another tenant's cache is not found"
    );
    assert_eq!(stored(&alice.json("GET", &path, None)).0, 1, "untouched");
}

#[test]
fn a_vault_must_be_a_sealed_age_file_of_a_bounded_size() {
    let world = World::start("vault-shape", Options::default());
    let path = world.path("/vault");
    let me = owner(&world, "owner");

    let too_big = put(&me, &path, 1, &sealed(1, LIMIT + 1));
    assert_eq!(too_big.status, 400, "{}", text(&too_big));
    assert_eq!(too_big.error_code(), "bad_request");
    let plain = put(&me, &path, 1, &[b'x'; 100]);
    assert_eq!(plain.status, 400, "no age header: {}", text(&plain));
    assert_eq!(put(&me, &path, 1, b"").status, 400, "empty");
    let short = put(&me, &path, 1, &AGE[..AGE.len() - 1]);
    assert_eq!(short.status, 400, "a cut header");
    let garbled = me.json(
        "PUT",
        &path,
        Some(&json!({"version": 1, "vault": "not base64!"})),
    );
    assert_eq!(garbled.status, 400, "{}", text(&garbled));
    let unpadded = me.json(
        "PUT",
        &path,
        Some(
            &json!({"version": 1, "vault": STANDARD.encode(sealed(1, 101)).trim_end_matches('=')}),
        ),
    );
    assert_eq!(unpadded.status, 400, "base64 is padded");
    let extra = me.json(
        "PUT",
        &path,
        Some(&json!({"version": 1, "vault": STANDARD.encode(sealed(1, 100)), "note": "x"})),
    );
    assert_eq!(extra.status, 400, "an unknown field");
    assert_eq!(
        me.json("GET", &path, None).status,
        404,
        "nothing of that was stored"
    );
    assert_eq!(
        put(&me, &path, 1, &sealed(1, AGE.len())).status,
        200,
        "the bare header is the smallest vault"
    );
    assert_eq!(put(&me, &path, 2, &sealed(2, LIMIT)).status, 200);
}

#[test]
fn deleting_a_vault_frees_the_next_put_to_start_at_one_again() {
    let world = World::start("vault-delete", Options::default());
    let path = world.path("/vault");
    let me = owner(&world, "owner");
    assert_eq!(
        me.json("DELETE", &path, None).status,
        404,
        "nothing to delete"
    );
    assert_eq!(put(&me, &path, 1, &sealed(1, 80)).status, 200);
    assert_eq!(put(&me, &path, 2, &sealed(2, 80)).status, 200);
    let deleted = me.json("DELETE", &path, None);
    assert_eq!(deleted.status, 204);
    assert!(deleted.body.is_empty());
    assert_eq!(me.json("GET", &path, None).status, 404);
    assert_eq!(me.json("DELETE", &path, None).status, 404, "once only");
    assert_eq!(put(&me, &path, 2, &sealed(3, 80)).status, 409);
    assert_eq!(put(&me, &path, 1, &sealed(3, 80)).status, 200);
    assert_eq!(stored(&me.json("GET", &path, None)).0, 1);
}

#[test]
fn deleting_a_cache_removes_its_vaults_and_leaves_the_others() {
    let world = World::start(
        "vault-teardown",
        Options {
            grace: "20s",
            url_lifetime: "15s",
            ..Options::default()
        },
    );
    let doomed = Party::on(&world.tenant, &world.admin, "doomed");
    let doomed_path = doomed.path("/vault");
    let kept = owner(&world, "kept");
    let on_doomed = |name: &str| {
        let created = token(
            &world.admin,
            name,
            &["read", "cache:admin"],
            &[&doomed.cache],
        );
        world
            .admin
            .with_token(created["token"].as_str().expect("token"))
    };
    let (first, second) = (on_doomed("first"), on_doomed("second"));
    for client in [&first, &second] {
        assert_eq!(put(client, &doomed_path, 1, &sealed(1, 70)).status, 200);
    }
    assert_eq!(
        put(&kept, &world.path("/vault"), 1, &sealed(2, 70)).status,
        200
    );
    let vaults = |cache: &[u8; 16]| rows_of(&world.server, "owner_vaults", "cache_id", cache);
    assert_eq!(vaults(&doomed.cache_bytes), 2);

    let deleted = world.admin.json(
        "DELETE",
        &format!("/v1/tenant/caches/{}", doomed.cache),
        None,
    );
    assert_eq!(deleted.status, 202);
    assert_eq!(first.json("GET", &doomed_path, None).status, 404);
    assert!(
        crate::support::fixture::wait_until(Duration::from_secs(60), || {
            vaults(&doomed.cache_bytes) == 0
        }),
        "the leader removes the vault rows"
    );
    assert_eq!(
        vaults(&world.cache_bytes),
        1,
        "another cache keeps its vault"
    );
    assert_eq!(stored(&kept.json("GET", &world.path("/vault"), None)).0, 1);
}
