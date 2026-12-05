//! The subcommands other than `serve`.

use crate::cli::NewOperatorToken;
use crate::config::{
    Config, Metadata, SecretSource, StoreConfig, Transport, parse_duration, signing_secret,
};
use crate::{keys, meta, tls, wiring};
use oxabl_cache_core::domain::operator::OperatorScopes;
use oxabl_cache_core::ids::CacheId;
use oxabl_cache_core::ports::{MetadataStore, ObjectStore};
use serde_json::json;
use std::path::Path;

const PLACEHOLDER_URL: &str = "http://localhost";

/// Creates missing key files, opens the database (which migrates it) and prints the
/// first operator token once, on stdout. A key from the environment is left alone.
pub(crate) async fn init(config: &Config) -> Result<(), String> {
    let files = [&config.url_key, &config.claim_key]
        .into_iter()
        .flatten()
        .filter_map(SecretSource::file);
    for path in files {
        if keys::create_if_missing(path)? {
            eprintln!("created key file {}", path.display());
        }
    }
    let app = wiring::build(config, PLACEHOLDER_URL).await?;
    let exists = app
        .engine
        .operator_tokens_exist()
        .await
        .map_err(|error| error.to_string())?;
    if exists {
        return Err("an operator token already exists; init mints the first one only".to_owned());
    }
    if let Some(tenant) = app
        .engine
        .ensure_single_tenant()
        .await
        .map_err(|error| error.to_string())?
    {
        eprintln!("single-tenant mode: the tenant is {tenant}");
    }
    let token = app
        .engine
        .create_operator_token("bootstrap".to_owned(), None, None)
        .await
        .map_err(|error| error.to_string())?;
    println!("{}", token.secret);
    eprintln!(
        "operator token printed once above; it expires at unix time {}",
        token.expires_at
    );
    Ok(())
}

/// Prints a fresh claim hash key once, on stdout, for `keys.claim_hash_key_env`.
pub(crate) fn keygen() -> Result<(), String> {
    print!("{}", keys::fresh_key_text()?);
    Ok(())
}

/// Opens the stores as `init` does (the metadata database is migrated), stores a scoped
/// operator token and prints it once, on stdout. Only `init` makes an unscoped token.
pub(crate) async fn create_operator_token(
    config: &Config,
    wanted: &NewOperatorToken,
) -> Result<(), String> {
    let scopes = OperatorScopes::parse(wanted.scopes.split(',').map(str::trim))
        .map_err(|error| error.to_string())?;
    let lifetime = wanted
        .expires
        .as_deref()
        .map(|text| {
            let duration = parse_duration(text)?;
            i64::try_from(duration.as_secs()).map_err(|_| "--expires is out of range".to_owned())
        })
        .transpose()?;
    let app = wiring::build(config, PLACEHOLDER_URL).await?;
    let token = app
        .engine
        .create_operator_token(wanted.name.clone(), lifetime, Some(scopes))
        .await
        .map_err(|error| error.to_string())?;
    println!("{}", token.secret);
    let names: Vec<&str> = scopes.iter().map(|scope| scope.name()).collect();
    eprintln!(
        "operator token {} with scopes {} printed once above; it expires at unix time {}",
        token.id,
        names.join(","),
        token.expires_at
    );
    Ok(())
}

/// Re-verifies the packs of one cache, or of every cache, and prints one JSON line per cache.
pub(crate) async fn scrub(config: &Config, only: Option<&str>) -> Result<(), String> {
    let app = wiring::build(config, PLACEHOLDER_URL).await?;
    let caches: Vec<CacheId> = match only {
        Some(text) => vec![
            text.parse()
                .map_err(|_| format!("`{text}` is not a cache id"))?,
        ],
        None => app
            .engine
            .metadata()
            .transact(|tx| Ok(tx.all_caches()?.into_iter().map(|cache| cache.id).collect()))
            .await
            .map_err(|error| error.to_string())?,
    };
    for cache in caches {
        let outcome = app
            .engine
            .scrub_cache(cache)
            .await
            .map_err(|error| error.to_string())?;
        println!(
            "{}",
            json!({
                "cache": cache.to_string(),
                "corrupt_segments": outcome.corrupt_segments,
                "entries_removed": outcome.entries_removed,
            })
        );
    }
    Ok(())
}

/// Writes a consistent copy of the SQLite metadata database to `to` while a server may be running.
pub(crate) fn backup(config: &Config, to: &Path) -> Result<(), String> {
    let Metadata::Sqlite(path) = &config.metadata else {
        return Err(
            "backup applies to SQLite metadata only: back up Postgres with base backups and WAL \
             archiving"
                .to_owned(),
        );
    };
    oxabl_cache_meta_sqlite::backup(path, to).map_err(|error| error.to_string())?;
    println!("{}", json!({"backup": to.display().to_string()}));
    Ok(())
}

/// Reads the secrets `serve` reads at start and checks their form, without opening the
/// database or the store, then prints one JSON line that names no secret, endpoint or bucket.
pub(crate) fn check_config(config: &Config) -> Result<(), String> {
    let listen = config
        .listen
        .ok_or("server.listen is not set and neither is PORT: name the address to serve on")?;
    if let Transport::Tls { cert, key } = &config.transport {
        tls::acceptor(cert, key)?;
    }
    meta::postgres_options(&config.metadata)?;
    if let (StoreConfig::Fs { .. }, Some(source)) = (&config.store, &config.url_key) {
        keys::read_url_keys(source)?;
    }
    if let Some(source) = &config.claim_key {
        keys::read_claim_key(source)?;
    }
    if let Some(notify) = &config.notify {
        signing_secret(&notify.secret)?;
    }
    println!(
        "{}",
        json!({
            "listen": listen.to_string(),
            "public_url": config.public_url,
            "tls": matches!(config.transport, Transport::Tls { .. }),
            "admin_on_public": config.public_admin.is_some(),
            "metrics_on_public": config
                .public_admin
                .as_ref()
                .is_some_and(|public| public.metrics_token.is_some()),
            "metadata": match config.metadata {
                Metadata::Sqlite(_) => "sqlite",
                Metadata::Postgres { .. } => "postgres",
            },
            "store": match config.store {
                StoreConfig::Fs { .. } => "fs",
                StoreConfig::S3(_) => "s3",
            },
            "claim_key": config.claim_key.is_some(),
            "notify": config.notify.is_some(),
        })
    );
    Ok(())
}

/// Prints what the configured object store supports.
pub(crate) async fn check_store(config: &Config) -> Result<(), String> {
    let app = wiring::build(config, PLACEHOLDER_URL).await?;
    let capabilities = app.engine.object_store().capabilities();
    println!(
        "{}",
        json!({
            "kind": capabilities.kind,
            "if_none_match": capabilities.if_none_match,
            "checksum_sha256": capabilities.checksum_sha256,
        })
    );
    Ok(())
}
