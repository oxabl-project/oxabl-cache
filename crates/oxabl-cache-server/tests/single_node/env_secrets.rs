//! Every secret named by a `*_env` variable instead of a file: the server runs on them
//! and prints none of them.

use crate::STORE;
use crate::support::fixture::World;
use crate::support::frames::{self, Entry};
use crate::support::http::{request, split_url};
use crate::support::objects::Kind;
use crate::support::server::{Options, keygen};
use oxabl_cache_format as format;
use serde_json::json;

fn assert_no_secret(stderr: &str, secrets: &[String]) {
    assert!(
        !secrets.is_empty(),
        "the world put its secrets into the environment"
    );
    for secret in secrets {
        let secret = secret.trim();
        assert!(
            !stderr.contains(secret),
            "a secret from the environment reached the log"
        );
    }
    assert!(
        !stderr.contains("db-password"),
        "the database password reached the log"
    );
}

#[test]
fn every_secret_can_come_from_the_environment_and_none_reaches_the_log() {
    let world = World::start(
        "env-secrets",
        Options {
            claim_key: true,
            secrets_from_env: true,
            ..Options::default()
        },
    );
    for file in ["url.key", "claim.key", "s3-key-id", "s3-secret"] {
        assert!(
            !world.server.dir.join(file).exists(),
            "{file} is not on disk: the server read it from the environment"
        );
    }

    let pack = frames::pack(world.cache_bytes, &[3_000]);
    let key = frames::lookup_id();
    let (_, statuses) = world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[Entry::new(key, 0)],
    );
    assert_eq!(statuses, vec![format::CommitStatus::Committed]);
    let (bytes, shape) = world.fetch(&world.reader, &[key]);
    let url = format::LookupResponse::decode(&bytes, &shape)
        .expect("OXLR")
        .packs[0]
        .url
        .to_owned();
    assert_eq!(
        world.get_object(&url, None).status,
        200,
        "an object URL signed with the key from the environment is served"
    );

    let policy = world.admin.json(
        "POST",
        "/v1/tenant/oidc/policies",
        Some(&json!({"name": "p", "issuer": "https://idp.example",
                     "claims": {"sub": "x"}, "grants": []})),
    );
    assert_eq!(
        (policy.status, policy.error_code().as_str()),
        (400, "bad_request"),
        "the claim key from the environment is loaded: the policy fails on its issuer, \
         not on a missing key"
    );
    assert_no_secret(&world.server.stderr(), &world.server.secrets);
}

#[test]
fn the_url_key_the_server_signs_with_is_the_value_of_its_variable() {
    if STORE != Kind::Fs {
        return;
    }
    let mut world = World::start(
        "env-url-key",
        Options {
            secrets_from_env: true,
            ..Options::default()
        },
    );
    let pack = frames::pack(world.cache_bytes, &[3_000]);
    let key = frames::lookup_id();
    world.publish(
        &world.ci,
        format::Namespace::Trusted,
        &pack,
        &[Entry::new(key, 0)],
    );
    let (bytes, shape) = world.fetch(&world.reader, &[key]);
    let url = format::LookupResponse::decode(&bytes, &shape)
        .expect("OXLR")
        .packs[0]
        .url
        .to_owned();
    let (_, path) = split_url(&url);
    let first = world.server.env_value("OXT_URL_KEY").expect("url key");

    let other = keygen();
    world.server.set_env("OXT_URL_KEY", &other);
    world.server.restart();
    let refused = request(&world.server.public, "GET", &path, &[], b"");
    assert_ne!(
        refused.status, 200,
        "another key in the variable no longer verifies the URL"
    );

    world
        .server
        .set_env("OXT_URL_KEY", &format!("{other},{first}"));
    world.server.restart();
    let verified = request(&world.server.public, "GET", &path, &[], b"");
    assert_eq!(
        verified.status, 200,
        "the earlier key, second in the variable, verifies the URL again"
    );
}
