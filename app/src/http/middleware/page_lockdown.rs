use laravel::config::{Env, Section};
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::view;

/// The fixed policy of the files under `/build/`. It has no nonce, so the files stay cacheable.
pub const STATIC_ASSET_POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'";

/// Origins one page may connect to besides the fixed ones, such as the tenant's identity
/// provider. A handler puts it in its response's extensions.
#[derive(Debug, Clone)]
pub struct PageConnectSrc(pub Vec<String>);

#[derive(Debug, Clone, Section)]
pub struct PageLockdown {
    /// Extra origins the page may connect to, separated by spaces.
    #[env(with = extra_connect_src_from_env)]
    pub extra_connect_src: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ViteDevServer {
    http: String,
    websocket: String,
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
    origin_with_scheme(entry, "https")
}

/// Accepts an http(s) origin, for the Vite dev server address in `public/hot`.
fn http_origin(entry: &str) -> Option<String> {
    origin_with_scheme(entry, "https").or_else(|| origin_with_scheme(entry, "http"))
}

impl ViteDevServer {
    fn from_hot_file(entry: &str) -> Option<Self> {
        let http = http_origin(entry)?;
        let websocket = websocket_origin(&http)?;

        Some(Self { http, websocket })
    }
}

/// CSP upgrades http to https, but not http to ws or https to wss.
fn websocket_origin(http_origin: &str) -> Option<String> {
    if let Some(authority) = http_origin.strip_prefix("http://") {
        return Some(format!("ws://{authority}"));
    }
    if let Some(authority) = http_origin.strip_prefix("https://") {
        return Some(format!("wss://{authority}"));
    }

    None
}

fn origin_with_scheme(entry: &str, scheme: &str) -> Option<String> {
    let rest = entry.strip_prefix(&format!("{scheme}://"))?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    if !matches!(path, "" | "/") || !valid_authority(authority) {
        return None;
    }

    Some(format!("{scheme}://{authority}"))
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

    let config = laravel::config();
    let mut extra = config.section::<PageLockdown>().extra_connect_src.clone();
    let vite = vite_dev_server(&config);
    let response = next.run(request).await;
    if let Some(page) = response.extensions().get::<PageConnectSrc>() {
        extra.extend(
            page.0
                .iter()
                .filter(|origin| !extra.contains(origin))
                .cloned()
                .collect::<Vec<_>>(),
        );
    }

    response
        .with_header("content-security-policy", policy(&nonce, &extra, vite.as_ref()))
        .with_header("cross-origin-opener-policy", "same-origin")
        .with_header("referrer-policy", "no-referrer")
}

/// Adds the fixed policy to every response from `public/build/`, including files and the owner
/// worker. Global middleware wraps the static file fallback, so no route is needed.
#[middleware]
pub async fn static_content_security_policy(request: Request, next: Next) -> Response {
    let is_build = request.path() == "/build" || request.path().starts_with("/build/");
    let response = next.run(request).await;

    if is_build {
        response.with_header("content-security-policy", STATIC_ASSET_POLICY)
    } else {
        response
    }
}

/// The Vite dev server's origins, only while the application itself runs in a development mode.
/// `vp dev` writes its address to `public/hot`; a production response never trusts that file.
fn vite_dev_server(config: &laravel::config::Config) -> Option<ViteDevServer> {
    let development = config.app.env.is_local() || config.app.env.as_str() == "development";
    if !development {
        return None;
    }

    let hot = std::fs::read_to_string(config.app.public_path("hot")).ok()?;
    ViteDevServer::from_hot_file(hot.trim())
}

fn policy(nonce: &str, extra_connect_src: &[String], vite: Option<&ViteDevServer>) -> String {
    let mut connect = vec!["'self'"];
    if let Some(vite) = vite {
        connect.push(&vite.http);
        connect.push(&vite.websocket);
    }
    connect.extend(extra_connect_src.iter().map(String::as_str));
    let connect = connect.join(" ");
    let vite_origin = vite.map(|vite| format!(" {}", vite.http)).unwrap_or_default();
    // Vite injects CSS in style elements and cannot read the nonce. CSP ignores 'unsafe-inline' when
    // a nonce is present, so the development policy replaces the nonce instead.
    let style_src = match vite {
        Some(_) => "'self' 'unsafe-inline'".to_string(),
        None => format!("'self' 'nonce-{nonce}'"),
    };

    format!(
        "default-src 'none'; \
         script-src 'nonce-{nonce}' 'strict-dynamic' 'wasm-unsafe-eval'{vite_origin}; \
         style-src {style_src}; \
         img-src 'self' data:; \
         font-src 'self'{vite_origin}; \
         connect-src {connect}; \
         worker-src 'self'; \
         frame-ancestors 'none'; \
         base-uri 'none'; \
         form-action 'self'; \
         require-trusted-types-for 'script'; \
         trusted-types oxabl-worker"
    )
}
