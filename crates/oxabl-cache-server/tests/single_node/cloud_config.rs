//! The committed Laravel Cloud configuration (`deploy/cloud/server.toml`) loads with the
//! variables Cloud injects and the deployer sets, refuses to load without any one of them,
//! naming what is missing, and never prints a secret.

use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_oxabl-cache-server");

fn config() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/cloud/server.toml")
}

/// The environment of a Cloud deployment, with fake values. Each secret is at least 20
/// characters, so finding one in the output means a leak.
fn cloud_env() -> Vec<(&'static str, String)> {
    vec![
        ("PORT", "3000".to_owned()),
        (
            "DATABASE_URL",
            "postgresql://cloud:fake-database-password-0001@ep-fake-endpoint-000000000000.\
             c-5.aws-us-east-1.pg.laravel.cloud:5432/main"
                .to_owned(),
        ),
        (
            "AWS_ACCESS_KEY_ID",
            "fake-bucket-access-key-id-0001".to_owned(),
        ),
        (
            "AWS_SECRET_ACCESS_KEY",
            "fake-bucket-secret-access-key-0001".to_owned(),
        ),
        (
            "OXABL_CACHED_STORE_ENDPOINT",
            "https://fedcba9876543210fedcba9876543210.r2.cloudflarestorage.com".to_owned(),
        ),
        (
            "OXABL_CACHED_STORE_BUCKET",
            "fls-fake-bucket-0001".to_owned(),
        ),
        (
            "OXABL_CACHED_SERVER_PUBLIC_URL",
            "https://cache.example.test".to_owned(),
        ),
        (
            "OXABL_CACHED_NOTIFY_URL",
            "https://app.example.test/hooks/cache".to_owned(),
        ),
        ("CLAIM_HASH_KEY", "0123456789abcdef".repeat(4)),
        (
            "CACHE_EVENTS_SECRET",
            "fake-cache-events-secret-0001-0001".to_owned(),
        ),
        (
            "OXABL_METRICS_TOKEN",
            "fake-metrics-token-0001-0001-0001".to_owned(),
        ),
    ]
}

/// What a refusal must name when the variable is missing: the variable itself, or for an
/// overlay the configuration key it sets.
const MISSING: &[(&str, &str)] = &[
    ("PORT", "neither is PORT"),
    ("DATABASE_URL", "DATABASE_URL"),
    ("AWS_ACCESS_KEY_ID", "AWS_ACCESS_KEY_ID"),
    ("AWS_SECRET_ACCESS_KEY", "AWS_SECRET_ACCESS_KEY"),
    ("OXABL_CACHED_STORE_ENDPOINT", "store.endpoint"),
    ("OXABL_CACHED_STORE_BUCKET", "store.bucket"),
    ("OXABL_CACHED_SERVER_PUBLIC_URL", "server.public_url"),
    ("OXABL_CACHED_NOTIFY_URL", "notify.url"),
    ("CLAIM_HASH_KEY", "CLAIM_HASH_KEY"),
    ("CACHE_EVENTS_SECRET", "CACHE_EVENTS_SECRET"),
    ("OXABL_METRICS_TOKEN", "OXABL_METRICS_TOKEN"),
];

/// Runs `check-config` on the Cloud file with exactly `env`, nothing inherited.
fn check(env: &[(&str, String)]) -> Output {
    Command::new(BIN)
        .arg("--config")
        .arg(config())
        .arg("check-config")
        .env_clear()
        .envs(env.iter().map(|(name, value)| (name, value)))
        .output()
        .expect("run")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_no_secret(output: &Output, env: &[(&str, String)]) {
    let printed = text(output);
    for (name, value) in env {
        if name.starts_with("OXABL_CACHED_") || *name == "PORT" {
            continue;
        }
        assert!(
            value.len() >= 20,
            "{name}: a fake secret is at least 20 characters"
        );
        assert!(
            !printed.contains(value.as_str()),
            "{name}'s value printed: {printed}"
        );
    }
    for part in SECRET_PARTS {
        assert!(part.len() >= 20, "`{part}` is long enough to mean a leak");
        assert!(!printed.contains(part), "`{part}` printed: {printed}");
    }
}

/// Parts of the URLs that must not print either: the database password and endpoint id, and
/// the R2 account id.
const SECRET_PARTS: &[&str] = &[
    "fake-database-password-0001",
    "ep-fake-endpoint-000000000000",
    "fedcba9876543210fedcba9876543210",
];

#[test]
fn the_cloud_config_loads_with_the_cloud_environment_and_prints_no_secret() {
    let env = cloud_env();
    let output = check(&env);
    assert!(output.status.success(), "refused: {}", text(&output));
    let summary: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("one JSON line on stdout");
    assert_eq!(summary["listen"], "[::]:3000", "{summary}");
    assert_eq!(
        summary["public_url"], "https://cache.example.test",
        "{summary}"
    );
    assert_eq!(summary["admin_on_public"], true, "{summary}");
    assert_eq!(summary["metrics_on_public"], true, "{summary}");
    assert_eq!(summary["metadata"], "postgres", "{summary}");
    assert_eq!(summary["store"], "s3", "{summary}");
    assert_eq!(summary["claim_key"], true, "{summary}");
    assert_eq!(summary["notify"], true, "{summary}");
    assert_eq!(summary["tls"], false, "{summary}");
    assert_no_secret(&output, &env);
}

#[test]
fn the_cloud_config_names_each_missing_variable() {
    let nothing = check(&[]);
    assert!(
        !nothing.status.success(),
        "loaded with no environment at all"
    );

    let env = cloud_env();
    assert_eq!(
        MISSING.len(),
        env.len(),
        "every variable has a refusal to check"
    );
    for (missing, named) in MISSING {
        let rest: Vec<(&str, String)> = env
            .iter()
            .filter(|(name, _)| name != missing)
            .cloned()
            .collect();
        assert_eq!(
            rest.len(),
            env.len() - 1,
            "{missing} is in the Cloud environment"
        );
        let output = check(&rest);
        assert!(!output.status.success(), "loaded without {missing}");
        assert!(
            text(&output).contains(named),
            "without {missing} the refusal does not name `{named}`: {}",
            text(&output)
        );
        assert_no_secret(&output, &rest);
    }
}

#[test]
fn the_cloud_config_refuses_a_pooled_database_url_a_short_events_secret_and_a_bad_claim_key() {
    let mut env = cloud_env();
    env.iter_mut()
        .filter(|(name, _)| *name == "DATABASE_URL")
        .for_each(|(_, url)| *url = url.replace("000000000000.", "000000000000-pooler."));
    let pooled = check(&env);
    assert!(
        !pooled.status.success(),
        "a pooled database URL was accepted"
    );
    assert!(text(&pooled).contains("DATABASE_URL"), "{}", text(&pooled));
    assert_no_secret(&pooled, &env);

    let mut env = cloud_env();
    env.iter_mut()
        .filter(|(name, _)| *name == "CACHE_EVENTS_SECRET")
        .for_each(|(_, secret)| secret.truncate(31));
    let short = check(&env);
    assert!(
        !short.status.success(),
        "a 31-character events secret was accepted"
    );
    assert!(
        text(&short).contains("CACHE_EVENTS_SECRET"),
        "{}",
        text(&short)
    );

    let mut env = cloud_env();
    env.iter_mut()
        .filter(|(name, _)| *name == "CLAIM_HASH_KEY")
        .for_each(|(_, key)| *key = key.to_uppercase());
    let claim = check(&env);
    assert!(
        !claim.status.success(),
        "an uppercase claim key was accepted"
    );
    assert!(text(&claim).contains("CLAIM_HASH_KEY"), "{}", text(&claim));
    assert_no_secret(&claim, &env);
}
