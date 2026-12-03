//! The validated server configuration.

mod env;
mod metadata;
mod raw;
mod secret;
mod store;
mod units;

pub(crate) use metadata::Metadata;
pub(crate) use secret::{Secret, SecretSource};
pub(crate) use store::StoreConfig;
pub(crate) use units::duration as parse_duration;

use oxabl_cache_core::Config as CoreConfig;
use oxabl_cache_core::config::{AdminRule, SingleTenant};
use oxabl_cache_http::log::Level;
use oxabl_cache_oidc::{Cidr, OidcSettings, Resolver};
use std::net::{Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How clients reach the listeners.
#[derive(Debug, Clone)]
pub(crate) enum Transport {
    /// TLS 1.3 from a certificate file and its private key.
    Tls { cert: PathBuf, key: SecretSource },
    /// Plaintext: a loopback listener, or a proxy terminates TLS upstream.
    Plaintext,
}

/// The least `gc.grace` must exceed `server.url_lifetime` by: a signed expiry has whole-second
/// resolution and is rounded up, so a URL outlives its lifetime by up to a second. Deployments
/// keep the default gap of many hours.
const MIN_GRACE_MARGIN: Duration = Duration::from_secs(2);

/// Garbage-collection timers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gc {
    pub interval: Duration,
    pub orphan_scan: Duration,
}

/// The shortest metrics token: a guessable one would publish the metrics.
const MIN_METRICS_TOKEN: usize = 32;

/// The operator API on the public listener, and the token of its `/metrics`.
#[derive(Debug, Clone)]
pub(crate) struct PublicAdmin {
    pub metrics_token: Option<Secret>,
}

/// The configuration of a node.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    /// `None` when neither `server.listen` nor `PORT` is set; `serve` then refuses to start.
    pub listen: Option<SocketAddr>,
    pub admin_listen: SocketAddr,
    pub metrics_listen: SocketAddr,
    pub public_url: Option<String>,
    pub public_admin: Option<PublicAdmin>,
    pub shutdown_timeout: Duration,
    pub transport: Transport,
    pub metadata: Metadata,
    pub store: StoreConfig,
    /// Signs object URLs of a local-disk store; an S3 store never reads it.
    pub url_key: Option<SecretSource>,
    pub claim_key: Option<SecretSource>,
    pub core: CoreConfig,
    pub gc: Gc,
    pub default_rate: u32,
    pub default_burst: u32,
    pub log_level: Level,
    pub oidc: OidcSettings,
    pub dashboard: Option<Dashboard>,
}

/// The web dashboard's files and the issuer origins its pages may call.
#[derive(Debug, Clone)]
pub(crate) struct Dashboard {
    pub dir: PathBuf,
    pub connect_src: Vec<String>,
}

fn address(name: &str, text: &str) -> Result<SocketAddr, String> {
    text.parse()
        .map_err(|_| format!("{name} `{text}` is not an address such as 127.0.0.1:8443"))
}

fn seconds(duration: Duration) -> Result<i64, String> {
    i64::try_from(duration.as_secs()).map_err(|_| "duration out of range".to_owned())
}

fn permille(ratio: f64, name: &str) -> Result<u64, String> {
    if (0.0..=1.0).contains(&ratio) {
        Ok((ratio * 1000.0).round() as u64)
    } else {
        Err(format!("{name} must lie between 0 and 1"))
    }
}

fn dns_server(text: &str) -> Result<std::net::SocketAddr, String> {
    text.parse()
        .or_else(|_| text.parse::<std::net::IpAddr>().map(|ip| (ip, 53).into()))
        .map_err(|_| format!("oidc.dns_servers entry `{text}` is not an address"))
}

fn tenancy(raw: &raw::Tenancy) -> Result<Option<SingleTenant>, String> {
    let admin_keys =
        raw.admin_issuer.is_some() || raw.admin_value.is_some() || raw.admin_claim.is_some();
    match raw.mode.as_deref() {
        None | Some("multi") => {
            if admin_keys || raw.name.is_some() {
                return Err(
                    "tenancy.name and tenancy.admin_* need tenancy.mode = \"single\"".into(),
                );
            }
            Ok(None)
        }
        Some("single") => {
            let admin = match (&raw.admin_issuer, &raw.admin_value) {
                (Some(issuer), Some(value)) => {
                    if !issuer.starts_with("https://") || value.is_empty() {
                        return Err("tenancy.admin_issuer is an https URL and tenancy.admin_value is not empty".into());
                    }
                    Some(AdminRule {
                        issuer: issuer.clone(),
                        claim: raw
                            .admin_claim
                            .clone()
                            .unwrap_or_else(|| "groups".to_owned()),
                        value: value.clone(),
                    })
                }
                (None, None) if raw.admin_claim.is_none() => None,
                _ => return Err("tenancy.admin_issuer and tenancy.admin_value go together".into()),
            };
            Ok(Some(SingleTenant {
                name: raw.name.clone().unwrap_or_else(|| "default".to_owned()),
                admin,
            }))
        }
        Some(_) => Err("tenancy.mode is single or multi".into()),
    }
}

/// Issuers the operator adds to the built-in shared ones: URLs of printable characters.
fn shared_issuers(raw: &[String]) -> Result<Vec<String>, String> {
    for url in raw {
        if url.is_empty() || !url.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "oidc.shared_issuers entry `{url}` is not a URL of printable characters"
            ));
        }
    }
    Ok(raw.to_vec())
}

fn oidc_settings(raw: &raw::Oidc) -> Result<OidcSettings, String> {
    let resolver = if raw.dns_servers.is_empty() {
        Resolver::System
    } else {
        Resolver::Servers(
            raw.dns_servers
                .iter()
                .map(|text| dns_server(text))
                .collect::<Result<_, _>>()?,
        )
    };
    let extra_ca_pem = match raw.extra_ca_file.as_deref().filter(|path| !path.is_empty()) {
        Some(path) => Some(
            std::fs::read(path)
                .map_err(|error| format!("cannot read oidc.extra_ca_file {path}: {error}"))?,
        ),
        None => None,
    };
    Ok(OidcSettings {
        issuer_allowlist: raw.issuer_allowlist.clone(),
        allowed_private_ranges: raw
            .allowed_private_ranges
            .iter()
            .map(|text| {
                Cidr::parse(text).map_err(|error| format!("oidc.allowed_private_ranges: {error}"))
            })
            .collect::<Result<_, _>>()?,
        resolver,
        extra_ca_pem,
    })
}

fn transport(raw: Option<raw::Tls>, listeners: &[(&str, SocketAddr)]) -> Result<Transport, String> {
    let upstream = raw.as_ref().is_some_and(|tls| tls.terminated_upstream);
    let transport = match raw {
        Some(raw::Tls {
            cert_file,
            key_file,
            key_env,
            terminated_upstream,
        }) => {
            let key = secret::source("tls.key", key_file, key_env)?;
            match (cert_file, key, terminated_upstream) {
                (Some(cert), Some(key), false) => Transport::Tls {
                    cert: cert.into(),
                    key,
                },
                (None, None, _) => Transport::Plaintext,
                _ => {
                    return Err(
                        "[tls] needs cert_file and key_file (or key_env) together, or \
                                terminated_upstream alone"
                            .to_owned(),
                    );
                }
            }
        }
        None => Transport::Plaintext,
    };
    if matches!(transport, Transport::Plaintext) && !upstream {
        for (name, addr) in listeners {
            if !addr.ip().is_loopback() {
                return Err(format!(
                    "{name} {addr} is not a loopback address: configure [tls] cert_file and \
                     key_file, or set tls.terminated_upstream = true behind a TLS proxy"
                ));
            }
        }
    }
    Ok(transport)
}

/// `server.listen`, else every address on the port `PORT` names, as a platform that
/// publishes one port sets it.
fn listen(text: Option<&str>) -> Result<Option<SocketAddr>, String> {
    if let Some(text) = text {
        return address("server.listen", text).map(Some);
    }
    match std::env::var("PORT") {
        Ok(port) => port
            .parse::<u16>()
            .map(|port| Some(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port))))
            .map_err(|_| format!("PORT `{port}` is not a port number")),
        Err(_) => Ok(None),
    }
}

fn public_admin(raw: &raw::Server) -> Result<Option<PublicAdmin>, String> {
    if !raw.admin_on_public {
        return match raw.metrics_token_env {
            Some(_) => Err("server.metrics_token_env needs server.admin_on_public = true".into()),
            None => Ok(None),
        };
    }
    let metrics_token = raw
        .metrics_token_env
        .as_deref()
        .map(|name| secret::from_env("server.metrics_token_env", name))
        .transpose()?;
    if metrics_token
        .as_ref()
        .is_some_and(|token| token.expose().len() < MIN_METRICS_TOKEN)
    {
        return Err(format!(
            "server.metrics_token_env: the metrics token is at least {MIN_METRICS_TOKEN} characters"
        ));
    }
    Ok(Some(PublicAdmin { metrics_token }))
}

impl Config {
    /// Reads, overlays with the environment and validates the file at `path`.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        Self::read(path, true)
    }

    /// Reads and validates the file at `path` without the environment overlay, for a
    /// command that reads two configurations and so cannot tell which one a variable is for.
    pub(crate) fn load_file(path: &Path) -> Result<Self, String> {
        Self::read(path, false)
    }

    fn read(path: &Path, overlay: bool) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let mut table: toml::Table = text
            .parse()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if overlay {
            env::overlay(&mut table, std::env::vars())?;
        }
        let raw: raw::Raw = table
            .try_into()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::from_raw(raw)
    }

    fn from_raw(raw: raw::Raw) -> Result<Self, String> {
        let listen = listen(raw.server.listen.as_deref())?;
        let bound = listen.unwrap_or(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)));
        let admin_listen = address(
            "server.admin_listen",
            raw.server
                .admin_listen
                .as_deref()
                .unwrap_or("127.0.0.1:9091"),
        )?;
        let metrics_listen = address(
            "server.metrics_listen",
            raw.server
                .metrics_listen
                .as_deref()
                .unwrap_or("127.0.0.1:9090"),
        )?;
        let transport = transport(
            raw.tls,
            &[
                ("server.listen", bound),
                ("server.admin_listen", admin_listen),
            ],
        )?;
        if raw.server.public_url.is_none() && bound.ip().is_unspecified() {
            return Err(
                "server.public_url is required when server.listen is a wildcard address or \
                 comes from PORT"
                    .to_owned(),
            );
        }
        let public_admin = public_admin(&raw.server)?;
        let oidc = oidc_settings(&raw.oidc)?;
        let single_tenant = tenancy(&raw.tenancy)?;
        let store = store::parse(raw.store)?;
        let url_key = secret::source("keys.url_key", raw.keys.url_key_file, raw.keys.url_key_env)?;
        if url_key.is_none() && matches!(store, StoreConfig::Fs { .. }) {
            return Err(
                "keys.url_key_file or keys.url_key_env is required for store kind fs".into(),
            );
        }
        let claim_key = secret::source(
            "keys.claim_hash_key",
            raw.keys.claim_hash_key_file,
            raw.keys.claim_hash_key_env,
        )?;
        if raw
            .log
            .format
            .as_deref()
            .is_some_and(|format| format != "json")
        {
            return Err("log.format is json".to_owned());
        }
        let log_level = match raw.log.level.as_deref() {
            None => Level::Info,
            Some(text) => Level::parse(text).ok_or("log.level is debug, info, warn or error")?,
        };
        let time = |text: &Option<String>, default: &str| {
            units::duration(text.as_deref().unwrap_or(default))
        };
        let url_lifetime = time(&raw.server.url_lifetime, "15m")?;
        let grace = time(&raw.gc.grace, "24h")?;
        let lease = time(&raw.gc.lease, "1h")?;
        let interval = time(&raw.gc.interval, "10m")?;
        let orphan_scan = time(&raw.gc.orphan_scan, "7d")?;
        let shutdown_timeout = time(&raw.server.shutdown_timeout, "10s")?;
        if interval.is_zero() || url_lifetime.is_zero() || lease.is_zero() {
            return Err("gc.interval, gc.lease and server.url_lifetime must be positive".into());
        }
        if grace < url_lifetime + MIN_GRACE_MARGIN {
            return Err(format!(
                "gc.grace must exceed server.url_lifetime by at least {}s: an upload URL issued \
                 before a deletion could otherwise land after the teardown",
                MIN_GRACE_MARGIN.as_secs()
            ));
        }
        let mut core = CoreConfig {
            url_lifetime_secs: seconds(url_lifetime)?,
            lease_secs: seconds(lease)?,
            grace_secs: seconds(grace)?,
            ..CoreConfig::default()
        };
        if let Some(batch) = raw.gc.batch {
            if batch == 0 {
                return Err("gc.batch must be positive".into());
            }
            core.gc_batch = batch;
        }
        if let Some(ratio) = raw.gc.compaction_live_ratio {
            core.compaction_live_permille = permille(ratio, "gc.compaction_live_ratio")?;
        }
        if let Some(ratio) = raw.defaults.soft_quota_ratio {
            core.evict_high_permille = permille(ratio, "defaults.soft_quota_ratio")?;
            core.evict_low_permille = core.evict_high_permille.saturating_sub(100);
        }
        core.single_tenant = single_tenant;
        core.shared_issuers = shared_issuers(&raw.oidc.shared_issuers)?;
        if let Some(days) = raw.defaults.retention_days {
            core.default_retention_days = days;
        }
        if let Some(quota) = &raw.defaults.hard_quota {
            core.default_hard_bytes = units::size(quota)?;
        }
        if let Some(most) = raw.defaults.max_caches {
            if most == 0 {
                return Err("defaults.max_caches must be positive".into());
            }
            core.max_caches_per_tenant = most;
        }
        Ok(Self {
            listen,
            admin_listen,
            metrics_listen,
            public_url: raw.server.public_url,
            public_admin,
            shutdown_timeout,
            transport,
            metadata: metadata::parse(&raw.metadata)?,
            store,
            url_key,
            claim_key,
            core,
            gc: Gc {
                interval,
                orphan_scan,
            },
            default_rate: raw.defaults.rate.unwrap_or(50),
            default_burst: raw.defaults.burst.unwrap_or(200),
            log_level,
            oidc,
            dashboard: raw.dashboard.map(|dashboard| Dashboard {
                dir: dashboard.dir.into(),
                connect_src: dashboard.connect_src,
            }),
        })
    }
}
