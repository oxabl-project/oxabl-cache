//! The `[webhooks]` section: the egress settings of calls to customer webhooks. Every key is
//! for tests and closed networks; by default a webhook reaches public addresses only.

use super::egress;
use super::raw;
use oxabl_cache_egress::{Cidr, Resolver};

/// How calls to customer webhooks reach out.
#[derive(Debug, Clone)]
pub(crate) struct Webhooks {
    pub allowed_private_ranges: Vec<Cidr>,
    pub resolver: Resolver,
    pub extra_ca_pem: Option<Vec<u8>>,
}

pub(crate) fn parse(raw: raw::Webhooks) -> Result<Webhooks, String> {
    Ok(Webhooks {
        allowed_private_ranges: egress::ranges("webhooks", &raw.allowed_private_ranges)?,
        resolver: egress::resolver("webhooks", &raw.dns_servers)?,
        extra_ca_pem: egress::extra_ca("webhooks", raw.extra_ca_file.as_deref())?,
    })
}
