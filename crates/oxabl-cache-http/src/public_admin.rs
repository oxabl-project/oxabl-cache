//! The operator API and `/metrics` on the public listener (`admin_on_public`). Only scoped
//! operator tokens pass, checked before routing; every refused attempt is counted, logged
//! without its token, and spends one token of a bucket shared by all callers.

use crate::app::{App, Backend};
use crate::auth::bearer;
use crate::ctx::RequestCtx;
use crate::error::ApiError;
use crate::log::{Level, emit};
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use oxabl_cache_core::Error;
use oxabl_cache_core::domain::operator::Operator;
use oxabl_cache_core::ids::CredentialId;
use serde_json::Value;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Refused attempts the bucket absorbs at once.
const ATTEMPT_BURST: f64 = 20.0;
/// Refused attempts the bucket absorbs per second after its burst.
const ATTEMPTS_PER_SEC: f64 = 1.0;
const PREFIX: &str = "/admin/v1";
/// The route label of an attempt refused before routing.
const GATED_ROUTE: &str = "/admin/v1/*";

/// Marks a request that arrived on the public listener.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OnPublic;

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    filled_at: Instant,
}

/// What the public listener serves besides the public API when `admin_on_public` is set.
pub struct PublicAdmin {
    metrics_token: Option<blake3::Hash>,
    attempts: Mutex<Bucket>,
}

impl fmt::Debug for PublicAdmin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PublicAdmin")
            .field("metrics", &self.metrics_token.is_some())
            .finish_non_exhaustive()
    }
}

impl PublicAdmin {
    /// The operator API on the public listener, and `/metrics` behind `metrics_token` when
    /// one is given.
    pub fn new(metrics_token: Option<&str>) -> Self {
        Self {
            metrics_token: metrics_token.map(|token| blake3::hash(token.as_bytes())),
            attempts: Mutex::new(Bucket {
                tokens: ATTEMPT_BURST,
                filled_at: Instant::now(),
            }),
        }
    }

    pub(crate) fn serves_metrics(&self) -> bool {
        self.metrics_token.is_some()
    }

    /// Whether `presented` is the metrics token; the comparison takes constant time.
    pub(crate) fn metrics_token_matches(&self, presented: &str) -> bool {
        self.metrics_token
            .is_some_and(|stored| stored == blake3::hash(presented.as_bytes()))
    }

    /// Seconds until the bucket holds a token again; `None` while it holds one.
    fn wait(&self, now: Instant) -> Option<u64> {
        let mut bucket = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        let elapsed = now.duration_since(bucket.filled_at).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * ATTEMPTS_PER_SEC).min(ATTEMPT_BURST);
        bucket.filled_at = now;
        if bucket.tokens >= 1.0 {
            None
        } else {
            Some(((1.0 - bucket.tokens) / ATTEMPTS_PER_SEC).ceil().max(1.0) as u64)
        }
    }

    fn spend(&self) {
        let mut bucket = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        bucket.tokens = (bucket.tokens - 1.0).max(0.0);
    }
}

fn is_admin_path(path: &str) -> bool {
    path == PREFIX
        || path
            .strip_prefix(PREFIX)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Counts and logs a refused operator credential. The line names the token by its public id
/// when it authenticated, never by its text.
pub(crate) fn refused<B: Backend>(
    app: &App<B>,
    ctx: Option<&RequestCtx>,
    reason: &'static str,
    listener: &'static str,
    token: Option<CredentialId>,
) {
    app.metrics.inc(
        "oxabl_cache_operator_refused_total",
        &[("listener", listener), ("reason", reason)],
        1,
    );
    let mut fields = vec![
        ("listener", Value::from(listener)),
        ("reason", Value::from(reason)),
    ];
    if let Some(ctx) = ctx {
        fields.push(("request_id", Value::from(ctx.id.as_str())));
    }
    if let Some(token) = token {
        fields.push(("token", Value::from(token.to_string())));
    }
    emit(Level::Warn, "operator_refused", fields);
}

async fn authenticate<B: Backend>(app: &App<B>, headers: &HeaderMap) -> Result<Operator, Error> {
    let token = bearer(headers).map_err(|_| Error::Unauthenticated)?;
    app.engine.authenticate_operator(token).await
}

/// Marks every request of the public listener and, with `admin_on_public`, lets a request
/// under `/admin/v1` reach the router only with a scoped operator token.
pub(crate) async fn gate<B: Backend>(
    State(app): State<Arc<App<B>>>,
    mut request: Request,
    next: Next,
) -> Response {
    request.extensions_mut().insert(OnPublic);
    let Some(public) = app.public_admin.as_ref() else {
        return next.run(request).await;
    };
    if !is_admin_path(request.uri().path()) {
        return next.run(request).await;
    }
    let ctx = request.extensions().get::<RequestCtx>().cloned();
    let refuse = |reason, token, error: Error| {
        if let Some(ctx) = &ctx {
            ctx.set_route(GATED_ROUTE);
        }
        refused(&app, ctx.as_ref(), reason, "public", token);
        ApiError::from(error).into_response()
    };
    if let Some(retry_after_secs) = public.wait(Instant::now()) {
        return refuse(
            "rate_limited",
            None,
            Error::RateLimited { retry_after_secs },
        );
    }
    match authenticate(&app, request.headers()).await {
        Ok(operator) if !operator.is_unscoped() => {
            request.extensions_mut().insert(operator);
            next.run(request).await
        }
        Ok(operator) => {
            public.spend();
            refuse(
                "unscoped",
                Some(operator.token),
                Error::Forbidden("the public listener accepts scoped operator tokens only"),
            )
        }
        Err(Error::Unauthenticated) => {
            public.spend();
            refuse("unauthenticated", None, Error::Unauthenticated)
        }
        Err(other) => ApiError::from(other).into_response(),
    }
}
