//! `AppMode`: what this install is, read from the environment at start.

use app::cache::CacheClient;
use app::config::mode::{AppMode, ServerUrl};
use laravel::testing::prelude::*;

/// The defaults, whatever the local `.env` sets: an empty variable counts as unset.
fn defaults() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "")
        .with_env("OPERATOR_CONSOLE", "")
        .with_env("CACHE_SERVER_URL", "")
        .with_env("CACHE_SERVER_PUBLIC_URL", "")
        .with_env("OXABL_OPERATOR_TOKEN", "")
        .create()
}

fn hosted_with_a_server() -> Application {
    app::testing::configure()
        .with_env("HOSTED", "true")
        .with_env("OPERATOR_CONSOLE", "true")
        .with_env("CACHE_SERVER_URL", "http://cache-server.internal:8443")
        .with_env("CACHE_SERVER_PUBLIC_URL", "https://cache.example.com/")
        .with_env("OXABL_OPERATOR_TOKEN", "oxo_operator_secret_value")
        .create()
}

fn one_address() -> Application {
    app::testing::configure()
        .with_env("CACHE_SERVER_URL", "https://cache.example.com")
        .with_env("CACHE_SERVER_PUBLIC_URL", "")
        .create()
}

#[laravel::test(app = defaults)]
fn a_self_hosted_install_sells_nothing_and_has_no_server_yet(app: Application) {
    let mode = app.config().section::<AppMode>();

    assert!(!mode.hosted);
    assert!(!mode.operator_console);
    assert_eq!(mode.cache_server_url, None);
    assert_eq!(mode.operator_token, None);
}

#[laravel::test(app = hosted_with_a_server)]
fn the_environment_sets_the_mode_and_both_server_addresses(app: Application) {
    let mode = app.config().section::<AppMode>();

    assert!(mode.hosted);
    assert!(mode.operator_console);
    assert_eq!(
        mode.cache_server_url.as_ref().map(ServerUrl::origin),
        Some("http://cache-server.internal:8443")
    );
    assert_eq!(
        mode.cache_server_public_url.as_ref().map(ServerUrl::origin),
        Some("https://cache.example.com")
    );
    assert_eq!(
        mode.operator_token.as_ref().map(|token| token.expose()),
        Some("oxo_operator_secret_value")
    );
}

#[laravel::test(app = hosted_with_a_server)]
fn the_operator_token_never_prints(app: Application) {
    let printed = format!("{:?}", app.config().section::<AppMode>());

    assert!(!printed.contains("oxo_operator_secret_value"), "{printed}");
    assert!(printed.contains("operator_token: Some([redacted])"), "{printed}");
}

#[laravel::test(app = one_address)]
fn the_public_address_defaults_to_the_one_the_app_calls(app: Application) {
    let mode = app.config().section::<AppMode>();

    assert_eq!(mode.cache_server_public_url, mode.cache_server_url);
}

#[laravel::test(app = one_address)]
async fn the_cache_client_is_a_service_once_the_server_is_set(_app: Application) {
    laravel::container::resolve::<CacheClient>()
        .await
        .expect("a cache client");
}

#[laravel::test(app = defaults)]
async fn without_a_server_the_cache_client_names_the_missing_variable(_app: Application) {
    let error = laravel::container::resolve::<CacheClient>()
        .await
        .err()
        .expect("no client");

    assert!(error.to_string().contains("CACHE_SERVER_URL"), "{error}");
}

#[laravel::test]
fn a_server_address_is_an_origin_and_nothing_more(_app: Application) {
    for refused in [
        "cache.example.com",
        "ftp://cache.example.com",
        "https://user:secret@cache.example.com",
        "https://cache.example.com/v1",
        "https://cache.example.com/?tenant=t",
        "https://cache.example.com/#top",
    ] {
        assert!(refused.parse::<ServerUrl>().is_err(), "{refused} is refused");
    }

    let accepted: ServerUrl = "HTTPS://Cache.Example.com:443/".parse().expect("an origin");
    assert_eq!(accepted.origin(), "https://cache.example.com");
}
