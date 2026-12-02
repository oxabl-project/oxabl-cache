use laravel::config::{Env, Section};
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::view;

#[derive(Debug, Clone, Section)]
pub struct PageLockdown {
    /// Extra origins the page may connect to, separated by spaces.
    #[env(with = extra_connect_src_from_env)]
    pub extra_connect_src: Vec<String>,
}

/// Reads `CACHE_EXTRA_CONNECT_SRC`, keeping only `https://host[:port]` origins.
fn extra_connect_src_from_env(env: &Env) -> Option<Vec<String>> {
    let raw = env.get::<String>("CACHE_EXTRA_CONNECT_SRC")?;
    let (origins, invalid) = parse_extra_connect_src(&raw);
    if !invalid.is_empty() {
        tracing::error!(
            entries = ?invalid,
            "ignoring CACHE_EXTRA_CONNECT_SRC entries that are not https://host[:port] origins"
        );
    }

    Some(origins)
}

fn parse_extra_connect_src(raw: &str) -> (Vec<String>, Vec<&str>) {
    let mut origins = Vec::new();
    let mut invalid = Vec::new();
    for entry in raw.split_whitespace() {
        match https_origin(entry) {
            Some(origin) => origins.push(origin),
            None => invalid.push(entry),
        }
    }

    (origins, invalid)
}

/// Accepts `https://host[:port]` with an optional trailing `/`, and nothing else.
fn https_origin(entry: &str) -> Option<String> {
    let rest = entry.strip_prefix("https://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    if !matches!(path, "" | "/") || !valid_authority(authority) {
        return None;
    }

    Some(format!("https://{authority}"))
}

fn valid_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, rest)) = bracketed.split_once(']') else {
            return false;
        };

        return host.parse::<std::net::Ipv6Addr>().is_ok() && valid_port_suffix(rest);
    }

    match authority.split_once(':') {
        Some((host, port)) => valid_host(host) && valid_port(port),
        None => valid_host(authority),
    }
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

fn valid_port_suffix(suffix: &str) -> bool {
    match suffix.strip_prefix(':') {
        Some(port) => valid_port(port),
        None => suffix.is_empty(),
    }
}

fn valid_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

/// Gives the view a per-request nonce and locks the page down with it.
#[middleware]
pub async fn content_security_policy(request: Request, next: Next) -> Response {
    let nonce = laravel::str::random(32);
    view::use_csp_nonce(&nonce);

    let extra = laravel::config().section::<PageLockdown>().extra_connect_src.clone();
    let response = next.run(request).await;

    response
        .with_header("content-security-policy", policy(&nonce, &extra))
        .with_header("cross-origin-opener-policy", "same-origin")
        .with_header("referrer-policy", "no-referrer")
}

fn policy(nonce: &str, extra_connect_src: &[String]) -> String {
    let connect = match extra_connect_src {
        [] => "'self'".to_owned(),
        origins => format!("'self' {}", origins.join(" ")),
    };

    format!(
        "default-src 'none'; \
         script-src 'nonce-{nonce}' 'strict-dynamic' 'wasm-unsafe-eval'; \
         style-src 'self' 'nonce-{nonce}'; \
         img-src 'self' data:; \
         font-src 'self'; \
         connect-src {connect}; \
         worker-src 'self'; \
         frame-ancestors 'none'; \
         base-uri 'none'; \
         form-action 'self'; \
         require-trusted-types-for 'script'; \
         trusted-types oxabl-worker"
    )
}
