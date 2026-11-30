//! The web dashboard: static files read once at start and served under `/app/` with a
//! locked-down Content Security Policy.

use axum::body::{Body, Bytes};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, LOCATION, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use std::collections::BTreeMap;
use std::path::Path;

/// Most files a dashboard directory may hold.
const MAX_FILES: usize = 4096;
/// Most bytes a dashboard directory may hold in all.
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Deepest directory nesting read.
const MAX_DEPTH: usize = 8;
/// The URL prefix the dashboard is served under.
pub const PREFIX: &str = "/app/";

struct Asset {
    body: Bytes,
    content_type: &'static str,
    immutable: bool,
}

/// The dashboard's files, held in memory, and the policy they are served with.
pub struct Dashboard {
    files: BTreeMap<String, Asset>,
    csp: HeaderValue,
}

fn content_type(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1;
    Some(match extension {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

fn origin_ok(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("https://") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
}

/// The Content Security Policy of every dashboard response; `connect` lists the
/// issuer origins the browser exchanges codes with.
pub fn policy(connect: &[String]) -> Result<String, String> {
    let mut sources = String::from("'self'");
    for origin in connect {
        if !origin_ok(origin) {
            return Err(format!(
                "dashboard connect_src entries are https origins with no path: {origin}"
            ));
        }
        sources.push(' ');
        sources.push_str(origin);
    }
    Ok(format!(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; \
         img-src 'self' data:; font-src 'self'; connect-src {sources}; worker-src 'self'; \
         frame-ancestors 'none'; base-uri 'none'; form-action 'none'; \
         require-trusted-types-for 'script'"
    ))
}

impl Dashboard {
    /// Reads every file under `dir`. Symbolic links, files of unknown types and
    /// anything past the limits are refused, so a mistake fails at start.
    pub fn load(dir: &Path, connect: &[String]) -> Result<Self, String> {
        let csp = HeaderValue::from_str(&policy(connect)?)
            .map_err(|_| "the dashboard policy is not a header value".to_owned())?;
        let mut files = BTreeMap::new();
        let mut total = 0u64;
        read_dir(dir, "", 0, &mut files, &mut total)?;
        if !files.contains_key("index.html") {
            return Err(format!("{} holds no index.html", dir.display()));
        }
        Ok(Self { files, csp })
    }

    /// The response for a path below [`PREFIX`].
    pub fn serve(&self, path: &str) -> Response {
        let wanted = if path.is_empty() || path.ends_with('/') {
            format!("{path}index.html")
        } else {
            path.to_owned()
        };
        if let Some(asset) = self.files.get(&wanted) {
            return self.respond(StatusCode::OK, asset);
        }
        if self.files.contains_key(&format!("{path}/index.html")) {
            return self.redirect(&format!("{PREFIX}{path}/"));
        }
        match self.files.get("404.html") {
            Some(asset) => self.respond(StatusCode::NOT_FOUND, asset),
            None => self.plain(StatusCode::NOT_FOUND),
        }
    }

    /// `/app` without its slash.
    pub fn root_redirect(&self) -> Response {
        self.redirect(PREFIX)
    }

    fn headers(&self, status: StatusCode) -> axum::http::response::Builder {
        Response::builder()
            .status(status)
            .header(CONTENT_SECURITY_POLICY, self.csp.clone())
            .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(X_FRAME_OPTIONS, "DENY")
            .header(REFERRER_POLICY, "no-referrer")
            .header(STRICT_TRANSPORT_SECURITY, "max-age=31536000")
            .header(
                HeaderName::from_static("cross-origin-opener-policy"),
                "same-origin",
            )
            .header(
                HeaderName::from_static("cross-origin-resource-policy"),
                "same-origin",
            )
    }

    fn respond(&self, status: StatusCode, asset: &Asset) -> Response {
        let cache = if asset.immutable {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        self.headers(status)
            .header(CONTENT_TYPE, asset.content_type)
            .header(CACHE_CONTROL, cache)
            .body(Body::from(asset.body.clone()))
            .unwrap_or_else(|_| internal())
    }

    fn redirect(&self, to: &str) -> Response {
        self.headers(StatusCode::PERMANENT_REDIRECT)
            .header(LOCATION, to)
            .body(Body::empty())
            .unwrap_or_else(|_| internal())
    }

    fn plain(&self, status: StatusCode) -> Response {
        self.headers(status)
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from("not found\n"))
            .unwrap_or_else(|_| internal())
    }
}

fn internal() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
}

fn read_dir(
    dir: &Path,
    prefix: &str,
    depth: usize,
    files: &mut BTreeMap<String, Asset>,
    total: &mut u64,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("{} nests deeper than {MAX_DEPTH}", dir.display()));
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: a name that is not UTF-8", entry.path().display()))?;
        let key = format!("{prefix}{name}");
        if kind.is_symlink() {
            return Err(format!(
                "{}: symbolic links are refused",
                entry.path().display()
            ));
        }
        if kind.is_dir() {
            read_dir(&entry.path(), &format!("{key}/"), depth + 1, files, total)?;
            continue;
        }
        let content_type = content_type(&name)
            .ok_or_else(|| format!("{}: a file of an unknown type", entry.path().display()))?;
        if files.len() >= MAX_FILES {
            return Err(format!("the dashboard holds more than {MAX_FILES} files"));
        }
        let body = std::fs::read(entry.path()).map_err(|e| format!("{key}: {e}"))?;
        *total += body.len() as u64;
        if *total > MAX_TOTAL_BYTES {
            return Err(format!(
                "the dashboard is larger than {MAX_TOTAL_BYTES} bytes"
            ));
        }
        let immutable = key.starts_with("_astro/");
        files.insert(
            key,
            Asset {
                body: Bytes::from(body),
                content_type,
                immutable,
            },
        );
    }
    Ok(())
}
