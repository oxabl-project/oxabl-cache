//! `cache-toml`: the ready `.oxabl/cache.toml` of a cache, byte for byte what the app's cache
//! page writes for the same cache, and a file the client accepts as its pin.

use std::fs;

use oxabl_cache_e2e::netns;
use oxabl_cache_e2e::released_readers::{BEFORE_LOGIN, OLDEST_SUPPORTED};
use serde_json::{Value, json};

use crate::approve::{ADDRESS, Joining};
use crate::support::person::Person;

const GUID: &str = "3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f";

/// The file the app renders (`app/src/cache/cache_toml.rs`) for these values.
fn app_file(
    server: &str,
    tenant: &str,
    cache: &str,
    owner_keys: &str,
    version: u64,
    login: Option<(&str, &str)>,
) -> String {
    let mut text = format!(
        "server = \"{server}\"\ntenant = \"{tenant}\"\ncache = \"{cache}\"\nowner_keys = [{owner_keys}]\nmin_roster_version = {version}\n"
    );
    if let Some((issuer, client_id)) = login {
        text.push_str(&format!(
            "\n[login]\nissuer = \"{issuer}\"\nclient_id = \"{client_id}\"\n"
        ));
    }
    text
}

/// The `owner_keys` array of the file `init` wrote, without its brackets.
fn pinned_owner_keys(env: &Joining) -> String {
    let file = fs::read_to_string(env.world.repo.path().join(".oxabl/cache.toml")).expect("file");
    let line = file
        .lines()
        .find(|line| line.starts_with("owner_keys = ["))
        .expect("owner_keys");
    line.trim_start_matches("owner_keys = [")
        .trim_end_matches(']')
        .to_owned()
}

/// The oldest client the project supports reads `text`, and the releases before `[login]` do
/// when it has no table (`oxabl-cache-client`'s `compat` test checks the app and invites).
fn read_by_every_supported_client(name: &str, text: &str) {
    let mut readers = vec![OLDEST_SUPPORTED];
    if !text.contains("[login]") {
        readers.push(BEFORE_LOGIN);
    }
    for reader in readers {
        assert_eq!(
            reader.refusal(text),
            None,
            "{name}: oxabl-cache-client {} refuses the file:\n{text}",
            reader.releases
        );
    }
}

async fn login_config(env: &Joining) -> Value {
    env.world
        .server
        .api(
            "",
            "GET",
            &format!("/v1/auth/login-config?tenant={}", env.world.tenant),
            None,
        )
        .await
        .json()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_file_is_the_one_the_app_writes_and_the_client_accepts_it_as_its_pin() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let admin = env.admin();
    let (server, tenant, cache) = (env.world.url(), env.world.tenant.clone(), env.cache.clone());
    let keys = pinned_owner_keys(&env);

    let before = admin.text(&["cache-toml"]).ok();
    assert_eq!(
        before.stdout,
        app_file(&server, &tenant, &cache, &keys, 1, None),
        "a tenant without sign-in has no [login]"
    );
    assert_eq!(before.stderr, "", "a file without [login] needs no note");
    read_by_every_supported_client("cache-toml", &before.stdout);
    let init = fs::read_to_string(env.world.repo.path().join(".oxabl/cache.toml")).expect("file");
    read_by_every_supported_client("init", &init);

    let proof = admin.secret_file("proof", &env.proof(GUID, 0, json!({})));
    admin
        .cli(&[
            "tenant",
            "sign-in",
            "set",
            "--issuer",
            &env.issuer,
            "--client-id",
            GUID,
            "--id-token-file",
            &proof.display().to_string(),
        ])
        .ok();
    let named = login_config(&env).await;
    assert_eq!(named["client_id"], GUID);
    let after = admin.text(&["cache-toml"]).ok();
    assert_eq!(
        after.stdout,
        app_file(
            &server,
            &tenant,
            &cache,
            &keys,
            1,
            Some((named["issuer"].as_str().expect("issuer"), GUID)),
        ),
        "[login] client_id is the one login-config names"
    );
    assert_eq!(
        after.stderr,
        "note: the [login] table needs oxabl-cache-client 0.4.0 or later; an older client, including an oxabl \
release that embeds one, refuses the file and turns the remote cache off. While one still reads the file, \
commit it without the table.\n",
        "the note names the minimum client on stderr, outside the file"
    );
    read_by_every_supported_client("cache-toml with [login]", &after.stdout);
    let as_json = admin.cli(&["cache-toml"]).ok().json();
    assert_eq!(as_json["cache_toml"], after.stdout.as_str());
    assert_eq!(as_json["cache"], cache);

    env.world.write_repo_file(&after.stdout);
    let vault = env.owner.cli(&["owner", "vault"]).ok().json();
    assert_eq!(
        vault["client_id"], GUID,
        "the client pins what the file says"
    );
    assert_eq!(vault["issuer"], env.issuer);

    let newcomer = Person::new("newcomer");
    let made = newcomer
        .cli(&["identity", "new", "--file", &newcomer.identity_arg()])
        .ok()
        .json();
    env.owner
        .cli(&[
            "member",
            "add",
            made["descriptor"].as_str().expect("descriptor"),
            "--label",
            "newcomer",
            "--role",
            "reader",
        ])
        .ok();
    let later = admin.text(&["cache-toml"]).ok();
    assert!(
        later.stdout.contains("min_roster_version = 2\n"),
        "the roster version moved: {}",
        later.stdout
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_address_clients_reach_the_cache_and_the_refusals() {
    if !netns::enter(&[ADDRESS]) {
        return;
    }
    let env = Joining::start().await;
    let mut admin = env.admin();
    let keys = pinned_owner_keys(&env);

    let public = admin
        .text(&["cache-toml", "--public-url", "https://cache.example.com/"])
        .ok();
    assert_eq!(
        public.stdout,
        app_file(
            "https://cache.example.com",
            &env.world.tenant,
            &env.cache,
            &keys,
            1,
            None
        )
    );
    for bad in [
        "https://cache.example.com/path",
        "ftp://cache.example.com",
        "not a url",
    ] {
        let refused = admin.cli(&["cache-toml", "--public-url", bad]).exits(2);
        assert_eq!(refused.stdout, "", "{bad}");
    }

    let member = env.reader().await;
    let refused = member.cli(&["cache-toml"]).exits(1);
    assert!(
        refused.stderr.contains("tenant:admin"),
        "{}",
        refused.stderr
    );
    assert_eq!(refused.stdout, "", "a member gets no file");

    let unknown = admin
        .cli(&["cache-toml", "--cache", "c_00000000000000000000000000"])
        .exits(1);
    assert!(unknown.stderr.contains("no cache"), "{}", unknown.stderr);

    admin.repo = None;
    let (server, tenant, cache) = (env.world.url(), env.world.tenant.clone(), env.cache.clone());
    let alone = admin
        .text(&[
            "cache-toml",
            "--server",
            &server,
            "--tenant",
            &tenant,
            "--cache",
            &cache,
        ])
        .ok();
    assert_eq!(
        alone.stdout,
        app_file(&server, &tenant, &cache, &keys, 1, None)
    );
    let no_cache = admin
        .cli(&["cache-toml", "--server", &server, "--tenant", &tenant])
        .exits(2);
    assert!(no_cache.stderr.contains("--cache"), "{}", no_cache.stderr);
}
