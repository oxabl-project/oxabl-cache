//! The egress settings a section names: private ranges its calls may reach, DNS servers and
//! extra trusted certificates.

use oxabl_cache_egress::{Cidr, Resolver};

fn dns_server(section: &str, text: &str) -> Result<std::net::SocketAddr, String> {
    text.parse()
        .or_else(|_| text.parse::<std::net::IpAddr>().map(|ip| (ip, 53).into()))
        .map_err(|_| format!("{section}.dns_servers entry `{text}` is not an address"))
}

/// The system resolver, or the DNS servers `servers` names.
pub(crate) fn resolver(section: &str, servers: &[String]) -> Result<Resolver, String> {
    if servers.is_empty() {
        return Ok(Resolver::System);
    }
    Ok(Resolver::Servers(
        servers
            .iter()
            .map(|text| dns_server(section, text))
            .collect::<Result<_, _>>()?,
    ))
}

/// The private ranges `texts` names.
pub(crate) fn ranges(section: &str, texts: &[String]) -> Result<Vec<Cidr>, String> {
    texts
        .iter()
        .map(|text| {
            Cidr::parse(text).map_err(|error| format!("{section}.allowed_private_ranges: {error}"))
        })
        .collect()
}

/// The PEM file `path` names, read now; an empty path names none.
pub(crate) fn extra_ca(section: &str, path: Option<&str>) -> Result<Option<Vec<u8>>, String> {
    match path.filter(|path| !path.is_empty()) {
        Some(path) => std::fs::read(path)
            .map(Some)
            .map_err(|error| format!("cannot read {section}.extra_ca_file {path}: {error}")),
        None => Ok(None),
    }
}
