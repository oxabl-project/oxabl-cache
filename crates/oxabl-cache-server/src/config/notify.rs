//! The `[notify]` section: the event sink's URL, its signing secret and the egress settings
//! of its calls.

use super::egress;
use super::raw;
use super::secret::{self, Secret, SecretSource};
use oxabl_cache_egress::{Cidr, Resolver, Target};

/// The shortest signing secret.
const MIN_SECRET: usize = 32;

/// The signing secret's text without a final line break; a short one is refused. The
/// message names the source, never the value.
pub(crate) fn signing_secret(source: &SecretSource) -> Result<Secret, String> {
    let secret = source.read("notify secret")?;
    let text = secret.expose().trim_end_matches(['\r', '\n']);
    if text.len() < MIN_SECRET {
        return Err(format!(
            "the notify secret ({}) is at least {MIN_SECRET} characters",
            source.describe()
        ));
    }
    Ok(Secret::new(text.to_owned()))
}

/// Where events go and how their requests are signed.
#[derive(Debug, Clone)]
pub(crate) struct Notify {
    pub url: String,
    pub secret: SecretSource,
    pub allowed_private_ranges: Vec<Cidr>,
    pub resolver: Resolver,
    pub extra_ca_pem: Option<Vec<u8>>,
}

/// The sink, or `None` without `notify.url`. The URL meets the egress guard's rules now; an
/// address a name resolves to is checked at each call. Messages never quote the URL, whose
/// query may hold a secret.
pub(crate) fn parse(raw: raw::Notify) -> Result<Option<Notify>, String> {
    let secret = secret::source("notify.secret", raw.secret_file, raw.secret_env)?;
    let Some(url) = raw.url else {
        let others = secret.is_some()
            || !raw.allowed_private_ranges.is_empty()
            || !raw.dns_servers.is_empty()
            || raw.extra_ca_file.is_some();
        return match others {
            true => Err("the [notify] settings need notify.url".to_owned()),
            false => Ok(None),
        };
    };
    let secret =
        secret.ok_or("notify.url needs notify.secret_file or notify.secret_env to sign events")?;
    if secret.file().is_none() {
        signing_secret(&secret)?;
    }
    let allowed_private_ranges = egress::ranges("notify", &raw.allowed_private_ranges)?;
    Target::parse(&url, &allowed_private_ranges)
        .map_err(|reason| format!("notify.url is refused: {reason}"))?;
    Ok(Some(Notify {
        url,
        secret,
        allowed_private_ranges,
        resolver: egress::resolver("notify", &raw.dns_servers)?,
        extra_ca_pem: egress::extra_ca("notify", raw.extra_ca_file.as_deref())?,
    }))
}
