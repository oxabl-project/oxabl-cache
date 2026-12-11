//! The `.oxabl/cache.toml` the app hands out, read as `oxabl-cache` reads it.

use crate::recorded::{Recorded, context};
use app::cache::{CacheId, CacheToml, Login, OwnerKey, TenantId};
use app::config::mode::ServerUrl;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use laravel::testing::prelude::*;
use serde::Deserialize;

const PUBLIC: &str = "https://cache.example.com";

/// The keys `oxabl-cache` accepts at the top level (`crates/oxabl-cache-client/src/config/repo_file.rs`).
const KEYS: [&str; 6] = ["server", "tenant", "cache", "owner_keys", "min_roster_version", "login"];

/// The shape `oxabl-cache` reads, field for field.
#[derive(Debug, Deserialize)]
struct RepoFile {
    server: String,
    tenant: String,
    cache: String,
    owner_keys: Vec<String>,
    min_roster_version: u64,
    login: Option<RepoLogin>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoLogin {
    issuer: String,
    client_id: Option<String>,
    device_client_id: Option<String>,
    loopback_client_id: Option<String>,
}

/// Parses as the client does: unknown top-level keys refused, owner keys in their one spelling.
fn read_as_the_client_does(text: &str) -> (RepoFile, Vec<[u8; 32]>) {
    let table: toml::Table = text.parse().expect("TOML");
    if let Some(key) = table.keys().find(|key| !KEYS.contains(&key.as_str())) {
        panic!("oxabl-cache refuses the key {key}");
    }
    let file: RepoFile = table.try_into().expect("the shape oxabl-cache reads");
    let keys = file
        .owner_keys
        .iter()
        .map(|text| {
            let encoded = text.strip_prefix("ed25519:").expect("ed25519: and base64");
            let bytes: [u8; 32] = STANDARD_NO_PAD
                .decode(encoded)
                .expect("unpadded base64")
                .try_into()
                .expect("32 bytes");
            assert_eq!(STANDARD_NO_PAD.encode(bytes), encoded, "the canonical spelling");
            bytes
        })
        .collect();

    (file, keys)
}

fn recorded_owner_keys() -> Vec<OwnerKey> {
    let body = Recorded::load("owner_keys.200").body.expect("a body");

    serde_json::from_value(body["owner_keys"].clone()).expect("owner keys")
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[laravel::test]
fn the_file_is_what_oxabl_cache_reads_and_writes(_app: Application) {
    let ctx = context();
    let server: ServerUrl = PUBLIC.parse().expect("an address");
    let keys = recorded_owner_keys();
    let client_id = format!("oxabl-cache:{}", ctx.tenant);
    let file = CacheToml {
        server: &server,
        tenant: &ctx.tenant,
        cache: &ctx.cache,
        owner_keys: &keys,
        roster_version: 12,
        login: Some(Login {
            issuer: &ctx.issuer,
            client_id: &client_id,
            device_client_id: None,
            loopback_client_id: None,
        }),
    };

    let text = file.render().expect("a file");

    let expected = format!(
        "server = \"{PUBLIC}\"\ntenant = \"{}\"\ncache = \"{}\"\nowner_keys = [\"{}\", \"{}\"]\nmin_roster_version = 12\n\n[login]\nissuer = \"{}\"\nclient_id = \"{client_id}\"\n",
        ctx.tenant,
        ctx.cache,
        keys[0].to_cache_toml(),
        keys[1].to_cache_toml(),
        ctx.issuer,
    );
    assert_eq!(text, expected, "the bytes `oxabl-cache` writes for an invite");
    let (read, key_bytes) = read_as_the_client_does(&text);
    assert_eq!(read.server, PUBLIC);
    assert_eq!(read.tenant, ctx.tenant.as_str());
    assert_eq!(read.cache, ctx.cache.as_str());
    assert_eq!(read.min_roster_version, 12);
    let login = read.login.expect("[login]");
    assert_eq!(login.issuer, ctx.issuer);
    assert_eq!(login.client_id.as_deref(), Some(client_id.as_str()));
    let hex_keys: Vec<String> = key_bytes.iter().map(hex).collect();
    assert_eq!(hex_keys, keys.iter().map(OwnerKey::to_hex).collect::<Vec<_>>());
}

#[laravel::test]
fn a_cache_without_a_roster_pins_the_first_version_and_no_login(_app: Application) {
    let ctx = context();
    let server: ServerUrl = format!("{PUBLIC}/").parse().expect("an address");
    let keys = recorded_owner_keys();

    let text = CacheToml {
        server: &server,
        tenant: &ctx.tenant,
        cache: &ctx.cache,
        owner_keys: &keys[..1],
        roster_version: 0,
        login: None,
    }
    .render()
    .expect("a file");

    assert!(text.ends_with("min_roster_version = 1\n"), "{text}");
    let (read, _) = read_as_the_client_does(&text);
    assert_eq!(read.server, PUBLIC, "no trailing slash");
    assert_eq!(read.min_roster_version, 1);
    assert!(read.login.is_none());
}

#[laravel::test]
fn a_value_with_quotes_or_control_characters_stays_one_value(_app: Application) {
    let ctx = context();
    let server: ServerUrl = PUBLIC.parse().expect("an address");
    let keys = recorded_owner_keys();
    let issuer = "https://idp.example.com/\"realm\"\\\nowner_keys = []";

    let text = CacheToml {
        server: &server,
        tenant: &ctx.tenant,
        cache: &ctx.cache,
        owner_keys: &keys,
        roster_version: 3,
        login: Some(Login {
            issuer,
            client_id: "app\u{7}",
            device_client_id: Some("device\"\nclient_id = \"x"),
            loopback_client_id: None,
        }),
    }
    .render()
    .expect("a file");

    let (read, read_keys) = read_as_the_client_does(&text);
    let login = read.login.expect("[login]");
    assert_eq!(login.issuer, issuer);
    assert_eq!(login.client_id.as_deref(), Some("app\u{7}"));
    assert_eq!(login.device_client_id.as_deref(), Some("device\"\nclient_id = \"x"));
    assert_eq!(read_keys.len(), 2);
}

#[laravel::test]
fn a_flow_key_is_written_only_when_its_client_id_differs(_app: Application) {
    let ctx = context();
    let server: ServerUrl = PUBLIC.parse().expect("an address");
    let keys = recorded_owner_keys();
    let file = |device: Option<&'static str>, loopback: Option<&'static str>| {
        CacheToml {
            server: &server,
            tenant: &ctx.tenant,
            cache: &ctx.cache,
            owner_keys: &keys,
            roster_version: 3,
            login: Some(Login {
                issuer: &ctx.issuer,
                client_id: "spa-client",
                device_client_id: device,
                loopback_client_id: loopback,
            }),
        }
        .render()
        .expect("a file")
    };
    let single = file(None, None);

    assert_eq!(
        file(Some("spa-client"), Some("spa-client")),
        single,
        "flows that use client_id add no key, so an older client reads the file"
    );
    let two = file(Some("native-client"), Some("native-client"));
    assert!(
        two.ends_with(
            "client_id = \"spa-client\"\ndevice_client_id = \"native-client\"\nloopback_client_id = \"native-client\"\n"
        ),
        "{two}"
    );
    let (read, _) = read_as_the_client_does(&file(None, Some("loopback-client")));
    let login = read.login.expect("[login]");
    assert_eq!(
        (
            login.client_id.as_deref(),
            login.device_client_id,
            login.loopback_client_id.as_deref()
        ),
        (Some("spa-client"), None, Some("loopback-client"))
    );
}

#[laravel::test]
fn the_login_table_of_a_single_id_sign_in_names_one_client_id(_app: Application) {
    let config: app::cache::LoginConfig =
        serde_json::from_value(Recorded::load("login_config.200").body.expect("a body")).expect("login-config");

    assert_eq!(
        Login::of(&config).table(),
        format!(
            "[login]\nissuer = \"{}\"\nclient_id = \"{}\"\n",
            config.issuer, config.client_id
        )
    );
}

#[laravel::test]
fn a_cache_without_owner_keys_has_no_file(_app: Application) {
    let ctx = context();
    let server: ServerUrl = PUBLIC.parse().expect("an address");

    let file = CacheToml {
        server: &server,
        tenant: &ctx.tenant,
        cache: &ctx.cache,
        owner_keys: &[],
        roster_version: 3,
        login: None,
    };

    assert_eq!(file.render(), None);
}

/// The files the root workspace reads with the oldest client the project supports
/// (`tests/e2e/src/released_readers.rs`, the `compat` test of `oxabl-cache-client`).
fn recorded_file(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/e2e/cache-toml")
        .join(name);

    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[laravel::test]
fn the_panel_writes_the_files_the_oldest_supported_client_is_tested_with(_app: Application) {
    let server: ServerUrl = PUBLIC.parse().expect("an address");
    let tenant: TenantId = "t_2h8k4m6p9q1r3s5t7v0w2x4y6z".parse().expect("a tenant");
    let cache: CacheId = "c_6v2k9q3m8x1r4t7w0y5z2b8n4d".parse().expect("a cache");
    let keys: Vec<OwnerKey> = ["07", "fb"]
        .iter()
        .map(|byte| byte.repeat(32).parse().expect("an owner key"))
        .collect();
    let file = |login: Option<Login<'static>>| CacheToml {
        server: &server,
        tenant: &tenant,
        cache: &cache,
        owner_keys: &keys,
        roster_version: 12,
        login,
    };
    let login = |device, loopback| Login {
        issuer: "https://idp.example.com/people",
        client_id: "spa-client",
        device_client_id: device,
        loopback_client_id: loopback,
    };

    for (name, written) in [
        ("app-without-login.toml", file(None)),
        ("app-login.toml", file(Some(login(None, None)))),
        (
            "app-flow-clients.toml",
            file(Some(login(Some("native-client"), Some("loopback-client")))),
        ),
    ] {
        assert_eq!(written.format(), 1, "{name}: every key the app writes is in format 1");
        assert_eq!(written.min_client(), "0.4.0", "{name}");
        assert_eq!(
            written.render().expect("a file"),
            recorded_file(name),
            "{name}: a change to what the app writes updates tests/e2e/cache-toml/{name}, which the oldest supported client reads"
        );
    }
}
