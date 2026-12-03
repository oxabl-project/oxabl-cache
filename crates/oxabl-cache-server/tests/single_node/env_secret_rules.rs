//! The rules of `*_env` secrets and of the metadata URL: a variable is named outside the
//! overlay, set and well formed; a refusal names the variable and never echoes the value.

use crate::support::cli::run;

const BASE: &str = "[server]
listen = \"127.0.0.1:0\"
[metadata]
url = \"sqlite://{dir}/meta.db\"
[store]
kind = \"fs\"
root = \"{dir}/objects\"
[keys]
url_key_file = \"{dir}/url.key\"
";

/// A value no message may contain.
const MARKER: &str = "hunter2-secret-marker";

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs `check-store` and returns its stderr, which must name a refusal.
fn refused(name: &str, config: &str, env: &[(&str, &str)]) -> String {
    let output = run(name, config, &["check-store"], env);
    assert!(
        !output.status.success(),
        "{name}: the configuration was accepted"
    );
    let message = stderr(&output);
    assert!(
        !message.contains(MARKER),
        "{name}: the refusal echoes the secret: {message}"
    );
    message
}

fn with_url_key_env(name: &str) -> String {
    BASE.replace(
        "url_key_file = \"{dir}/url.key\"",
        &format!("url_key_env = \"{name}\""),
    )
}

#[test]
fn a_secret_variable_is_named_outside_the_overlay_set_and_well_formed() {
    let overlay = refused(
        "env-overlay-prefix",
        &with_url_key_env("OXABL_CACHED_SERVER_PUBLIC_URL"),
        &[("OXABL_CACHED_SERVER_PUBLIC_URL", MARKER)],
    );
    assert!(
        overlay.contains("starts with OXABL_CACHED_"),
        "a variable the overlay also reads is refused: {overlay}"
    );

    let unset = refused("env-unset", &with_url_key_env("OXT_NEVER_SET"), &[]);
    assert!(
        unset.contains("OXT_NEVER_SET") && unset.contains("not set"),
        "{unset}"
    );
    let empty = refused(
        "env-empty",
        &with_url_key_env("OXT_EMPTY"),
        &[("OXT_EMPTY", "")],
    );
    assert!(empty.contains("empty"), "{empty}");

    let both = refused(
        "env-both",
        &BASE.replace(
            "url_key_file = \"{dir}/url.key\"",
            "url_key_file = \"{dir}/url.key\"\nurl_key_env = \"OXT_KEY\"",
        ),
        &[("OXT_KEY", MARKER)],
    );
    assert!(both.contains("exclude each other"), "{both}");

    let malformed = refused(
        "env-malformed-url-key",
        &with_url_key_env("OXT_KEY"),
        &[("OXT_KEY", MARKER)],
    );
    assert!(
        malformed.contains("environment variable OXT_KEY"),
        "{malformed}"
    );
    let key = "0123456789abcdef".repeat(4);
    let claim = refused(
        "env-malformed-claim-key",
        &format!(
            "{}claim_hash_key_env = \"OXT_CLAIM\"\n",
            with_url_key_env("OXT_KEY")
        ),
        &[("OXT_KEY", &key), ("OXT_CLAIM", MARKER)],
    );
    assert!(claim.contains("OXT_CLAIM"), "{claim}");

    let s3 = refused(
        "env-empty-s3-secret",
        &BASE.replace(
            "kind = \"fs\"\nroot = \"{dir}/objects\"",
            "kind = \"s3\"\nendpoint = \"http://127.0.0.1:1\"\nregion = \"r\"\n\
             bucket = \"a-bucket\"\npath_style = true\naccess_key_id_env = \"OXT_ID\"\n\
             secret_access_key_env = \"OXT_S3\"",
        ),
        &[("OXT_ID", "id"), ("OXT_S3", "   ")],
    );
    assert!(
        s3.contains("secret access key environment variable OXT_S3 is empty"),
        "{s3}"
    );
}

#[test]
fn the_url_key_is_optional_for_an_s3_store_and_required_for_a_local_disk() {
    let no_key = BASE.replace("url_key_file = \"{dir}/url.key\"\n", "");
    let fs = refused("url-key-fs", &no_key, &[]);
    assert!(fs.contains("keys.url_key_file"), "{fs}");

    let s3 = no_key.replace(
        "kind = \"fs\"\nroot = \"{dir}/objects\"",
        "kind = \"s3\"\nendpoint = \"http://127.0.0.1:1\"\nregion = \"r\"\n\
         bucket = \"a-bucket\"\npath_style = true\naccess_key_id_env = \"OXT_ID\"\n\
         secret_access_key_env = \"OXT_S3\"",
    );
    let s3 = s3.replace("[keys]\n", "");
    let reached = refused("url-key-s3", &s3, &[("OXT_ID", "id"), ("OXT_S3", MARKER)]);
    assert!(
        reached.contains("cannot open the object store"),
        "without [keys] an S3 configuration is valid and the store is reached: {reached}"
    );
}

fn postgres(url_line: &str) -> String {
    BASE.replace("url = \"sqlite://{dir}/meta.db\"", url_line)
}

#[test]
fn the_metadata_url_guard_refuses_a_pooler_and_tls_parameters_the_server_cannot_honour() {
    let password = format!("postgres://app:{MARKER}@");
    for (name, url, needle) in [
        (
            "guard-pooler",
            format!("{password}ep-calm-sun-123456-pooler.us-east-2.aws.neon.tech/db"),
            "-pooler",
        ),
        (
            "guard-pooler-upper",
            format!("{password}EP-CALM-POOLER.example.com:5432/db"),
            "-pooler",
        ),
        (
            "guard-pooler-param",
            format!("{password}127.0.0.1/db?host=ep-x-pooler.example.com"),
            "-pooler",
        ),
        (
            "guard-pooler-list",
            format!("{password}127.0.0.1:5432,ep-x-pooler.example.com:5432/db"),
            "-pooler",
        ),
        (
            "guard-verify-full",
            format!("{password}127.0.0.1/db?sslmode=verify-full"),
            "sslmode=require",
        ),
        (
            "guard-verify-ca",
            format!("{password}127.0.0.1/db?sslmode=verify-ca"),
            "sslmode=require",
        ),
        (
            "guard-verify-encoded",
            format!("{password}127.0.0.1/db?sslmode=%76erify-full"),
            "sslmode=require",
        ),
        (
            "guard-channel-binding-encoded",
            format!("{password}127.0.0.1/db?channel%5Fbinding=require"),
            "channel_binding",
        ),
        (
            "guard-channel-binding",
            format!("{password}127.0.0.1/db?sslmode=require&channel_binding=require"),
            "channel_binding",
        ),
        (
            "guard-channel-binding-off",
            format!("{password}127.0.0.1/db?channel_binding=disable"),
            "channel_binding",
        ),
    ] {
        let message = refused(
            name,
            &postgres("url_env = \"OXT_DATABASE_URL\""),
            &[("OXT_DATABASE_URL", &url)],
        );
        assert!(
            message.contains(needle) && message.contains("OXT_DATABASE_URL"),
            "{name}: {message}"
        );
    }
    let in_file = refused(
        "guard-pooler-file",
        &postgres("url = \"postgres://app@db-pooler.example.com/db\""),
        &[],
    );
    assert!(in_file.contains("-pooler"), "{in_file}");

    let direct = refused(
        "guard-direct-with-password",
        &postgres("url_env = \"OXT_DATABASE_URL\""),
        &[(
            "OXT_DATABASE_URL",
            &format!("{password}127.0.0.1:1/db?sslmode=disable"),
        )],
    );
    assert!(
        direct.contains("cannot open the metadata database"),
        "a direct URL with a password from the environment passes the guard: {direct}"
    );
    let not_postgres = refused(
        "guard-other-scheme",
        &postgres("url_env = \"OXT_DATABASE_URL\""),
        &[("OXT_DATABASE_URL", &format!("mysql://app:{MARKER}@h/db"))],
    );
    assert!(
        not_postgres.contains("the metadata url in OXT_DATABASE_URL"),
        "{not_postgres}"
    );
    let password_in_file = refused(
        "guard-password-in-file",
        &postgres(&format!("url = \"postgres://app:{MARKER}@127.0.0.1/db\"")),
        &[],
    );
    assert!(password_in_file.contains("url_env"), "{password_in_file}");
}
