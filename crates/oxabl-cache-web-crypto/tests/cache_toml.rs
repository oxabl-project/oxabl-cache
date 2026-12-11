//! The dashboard reads a repository's `.oxabl/cache.toml` as the client does: a file the client
//! refuses is refused with the client's message, and the pins of a file it reads are the ones the
//! client's owner commands pin.

use std::fs;
use std::path::{Path, PathBuf};

use oxabl_cache_client::Config;
use oxabl_cache_web_crypto::read_cache_toml;
use serde_json::{Value, json};

const TENANT: &str = "t_2h8k4m6p9q1r3s5t7v0w2x4y6z";
const CACHE: &str = "c_6v2k9q3m8x1r4t7w0y5z2b8n4d";

fn recorded(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/e2e/cache-toml")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// What today's client says when it reads `text` from a repository.
fn client_refusal(name: &str, text: &str) -> Option<String> {
    let repo = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cache-toml-{name}"));
    fs::create_dir_all(repo.join(".oxabl")).expect("directory");
    fs::write(repo.join(".oxabl/cache.toml"), text).expect("file");
    let refusal = Config::from_repo(&repo)
        .err()
        .map(|error| error.to_string());
    fs::remove_dir_all(&repo).expect("clean up");
    refusal
}

fn pins(text: &str) -> Value {
    let read = read_cache_toml(text).unwrap_or_else(|error| panic!("refused: {error}"));
    serde_json::from_str(&read).expect("JSON")
}

#[test]
fn a_file_of_a_newer_format_is_refused_with_the_clients_message() {
    let text = format!("format = 2\n{}", recorded("app-login.toml"));
    let refusal = read_cache_toml(&text).expect_err("a format 2 file");
    assert_eq!(
        refusal,
        ".oxabl/cache.toml has format 2; this client reads format 1 or lower: upgrade to a newer oxabl-cache-client"
    );
    assert_eq!(Some(refusal), client_refusal("newer", &text));
}

#[test]
fn a_multi_line_string_that_spells_a_login_table_pins_nothing() {
    let text = format!(
        "{}notes = \"\"\"\n[login]\nissuer = \"https://other.example.com\"\n\"\"\"\n",
        recorded("app-without-login.toml")
    );
    let refusal = read_cache_toml(&text).expect_err("an unknown key");
    assert!(refusal.contains("unknown key `notes`"), "{refusal}");
    assert_eq!(Some(refusal), client_refusal("multi-line", &text));
}

#[test]
fn a_duplicate_key_is_refused_with_the_clients_message() {
    let text = format!(
        "{}issuer = \"https://other.example.com\"\n",
        recorded("app-login.toml")
    );
    let refusal = read_cache_toml(&text).expect_err("a duplicate issuer");
    assert!(refusal.contains("duplicate key"), "{refusal}");
    assert_eq!(Some(refusal), client_refusal("duplicate", &text));
}

#[test]
fn a_file_with_a_client_secret_or_a_bad_owner_key_is_refused_with_the_clients_message() {
    let login = recorded("app-login.toml");
    for (name, text) in [
        ("secret", format!("{login}client_secret = \"x\"\n")),
        (
            "owner-key",
            login.replace(
                "ed25519:BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
                "ed25519:AAAA",
            ),
        ),
        ("no-version", login.replace("min_roster_version = 12\n", "")),
    ] {
        let refusal = read_cache_toml(&text).expect_err(name);
        assert_eq!(Some(refusal), client_refusal(name, &text), "{name}");
    }
}

#[test]
fn a_file_the_client_reads_gives_the_pins_a_vault_takes() {
    assert_eq!(client_refusal("login", &recorded("app-login.toml")), None);
    assert_eq!(
        pins(&recorded("app-login.toml")),
        json!({
            "tenant": TENANT,
            "cache": CACHE,
            "issuer": "https://idp.example.com/people",
            "client_id": "spa-client",
        })
    );
    assert_eq!(
        pins(&recorded("app-flow-clients.toml"))["client_id"],
        "loopback-client",
        "join tokens carry the loopback client id"
    );
    assert_eq!(
        pins(&recorded("app-without-login.toml")),
        json!({ "tenant": TENANT, "cache": CACHE, "issuer": null, "client_id": null })
    );
}
