use laravel::config::Section;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::view;

#[derive(Debug, Clone, Section)]
pub struct PageLockdown {
    /// Extra origins the page may connect to, separated by spaces.
    #[env("CACHE_EXTRA_CONNECT_SRC", default = "")]
    pub extra_connect_src: String,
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

fn policy(nonce: &str, extra_connect_src: &str) -> String {
    let connect = match extra_connect_src.trim() {
        "" => "'self'".to_owned(),
        extra => format!("'self' {extra}"),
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
