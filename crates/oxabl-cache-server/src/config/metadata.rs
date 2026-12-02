//! The `[metadata]` section: where the metadata database lives.

use super::raw;
use super::secret::{self, Secret, SecretSource};
use super::units;
use std::path::PathBuf;
use std::time::Duration;

const DEFAULT_POOL: usize = 16;
const DEFAULT_STATEMENT_TIMEOUT: &str = "120s";
const DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT: &str = "60s";
const LONGEST_TIMEOUT: Duration = Duration::from_secs(3600);

/// The metadata database.
#[derive(Debug, Clone)]
pub(crate) enum Metadata {
    /// A SQLite file; the single process runs garbage collection.
    Sqlite(PathBuf),
    /// A Postgres database shared by several nodes.
    Postgres {
        /// The URL, which may carry a password when it comes from the environment.
        url: Secret,
        password: Option<SecretSource>,
        ca_file: Option<PathBuf>,
        max_connections: usize,
        statement_timeout: Duration,
        idle_in_transaction_timeout: Duration,
    },
}

/// The URL and how a message may name it: a URL from the file is quoted, one from the
/// environment only by its variable.
struct Url {
    text: String,
    from_env: Option<String>,
}

impl Url {
    fn named(&self) -> String {
        match &self.from_env {
            Some(name) => format!("the metadata url in {name}"),
            None => format!("metadata url `{}`", self.text),
        }
    }
}

fn url(raw: &raw::Metadata) -> Result<Url, String> {
    match (&raw.url, &raw.url_env) {
        (Some(_), Some(_)) => Err("metadata.url and metadata.url_env exclude each other".into()),
        (Some(text), None) => Ok(Url {
            text: text.clone(),
            from_env: None,
        }),
        (None, Some(name)) => Ok(Url {
            text: secret::from_env("metadata.url_env", name)?
                .expose()
                .to_owned(),
            from_env: Some(name.clone()),
        }),
        (None, None) => Err("[metadata] needs url or url_env".into()),
    }
}

fn carries_password(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let userinfo = authority.rsplit_once('@').map(|(userinfo, _)| userinfo);
    userinfo.is_some_and(|userinfo| userinfo.contains(':'))
        || query(url).any(|(key, _)| key == "password")
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                index += 3;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The decoded `key=value` pairs of the URL's query.
fn query(url: &str) -> impl Iterator<Item = (String, String)> + '_ {
    url.split_once('?')
        .map_or("", |(_, query)| query)
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decoded(key), percent_decoded(value))
        })
}

/// The hosts of the URL: those of its authority and of `host=` parameters.
fn hosts(url: &str) -> Vec<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let hostlist = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hosts)| hosts);
    let mut found: Vec<String> = hostlist
        .split(',')
        .map(|host| {
            if host.starts_with('[') {
                host.split(']').next().unwrap_or(host).to_owned()
            } else {
                host.split(':').next().unwrap_or(host).to_owned()
            }
        })
        .map(|host| percent_decoded(&host))
        .collect();
    for (key, value) in query(url) {
        if key == "host" {
            found.extend(value.split(',').map(str::to_owned));
        }
    }
    found
}

/// Refuses what the server cannot run on: a connection pooler, whose transaction mode
/// refuses the startup options and shares session advisory locks between clients, and
/// TLS parameters its TLS stack cannot honour.
fn guard(url: &Url) -> Result<(), String> {
    let pooler = hosts(&url.text).iter().any(|host| {
        host.split('.')
            .next()
            .is_some_and(|label| label.to_ascii_lowercase().ends_with("-pooler"))
    });
    if pooler {
        return Err(format!(
            "{} names a connection pooler (a host whose first label ends in `-pooler`): use \
             the database's direct connection string; the server sets startup options and \
             holds session locks that a pooler breaks",
            url.named()
        ));
    }
    for (key, value) in query(&url.text) {
        if key == "sslmode" && value.starts_with("verify") {
            return Err(format!(
                "{} sets sslmode to verify-ca or verify-full: use sslmode=require, which here \
                 already verifies the server's certificate chain and host name \
                 (metadata.ca_file names a private CA)",
                url.named()
            ));
        }
        if key == "channel_binding" {
            return Err(format!(
                "{} sets channel_binding: remove it; the server's TLS does not bind SCRAM to \
                 the channel, and verifies the server's certificate and host name instead",
                url.named()
            ));
        }
    }
    Ok(())
}

pub(super) fn parse(raw: &raw::Metadata) -> Result<Metadata, String> {
    let url = url(raw)?;
    if let Some(path) = url.text.strip_prefix("sqlite://") {
        if path.is_empty() {
            return Err(format!("{} names no SQLite file", url.named()));
        }
        if raw.password_file.is_some()
            || raw.password_env.is_some()
            || raw.ca_file.is_some()
            || raw.max_connections.is_some()
            || raw.statement_timeout.is_some()
            || raw.idle_in_transaction_timeout.is_some()
        {
            return Err(
                "metadata.password_file, password_env, ca_file, max_connections, \
                 statement_timeout and idle_in_transaction_timeout apply to postgres only"
                    .to_owned(),
            );
        }
        return Ok(Metadata::Sqlite(PathBuf::from(path)));
    }
    if url.text.starts_with("postgres://") || url.text.starts_with("postgresql://") {
        if url.from_env.is_none() && carries_password(&url.text) {
            return Err(
                "the metadata url must not carry a password: use password_file, or url_env"
                    .to_owned(),
            );
        }
        guard(&url)?;
        let max_connections = raw.max_connections.unwrap_or(DEFAULT_POOL);
        if max_connections == 0 {
            return Err("metadata.max_connections must be positive".to_owned());
        }
        let timeout = |text: &Option<String>, default: &str, name: &str| {
            let timeout = units::duration(text.as_deref().unwrap_or(default))?;
            if timeout.is_zero() || timeout > LONGEST_TIMEOUT {
                return Err(format!("metadata.{name} must be positive and at most 1h"));
            }
            Ok(timeout)
        };
        let statement_timeout = timeout(
            &raw.statement_timeout,
            DEFAULT_STATEMENT_TIMEOUT,
            "statement_timeout",
        )?;
        let idle_in_transaction_timeout = timeout(
            &raw.idle_in_transaction_timeout,
            DEFAULT_IDLE_IN_TRANSACTION_TIMEOUT,
            "idle_in_transaction_timeout",
        )?;
        return Ok(Metadata::Postgres {
            password: secret::source(
                "metadata.password",
                raw.password_file.clone(),
                raw.password_env.clone(),
            )?,
            url: Secret::new(url.text),
            ca_file: raw.ca_file.as_ref().map(PathBuf::from),
            max_connections,
            statement_timeout,
            idle_in_transaction_timeout,
        });
    }
    Err(format!(
        "{} is not sqlite://<path> or postgres://...",
        url.named()
    ))
}
