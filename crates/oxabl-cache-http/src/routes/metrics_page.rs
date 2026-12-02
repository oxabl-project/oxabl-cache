//! `GET /metrics` on the metrics listener, and on the public listener behind its token.

use crate::app::{App, Backend};
use crate::auth::bearer;
use crate::ctx::RequestCtx;
use crate::error::ApiError;
use crate::public_admin::refused;
use axum::Extension;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use oxabl_cache_core::Error;
use std::sync::Arc;

fn page<B: Backend>(app: &App<B>) -> Response {
    let mut response = Response::new(Body::from(app.metrics.render()));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; version=0.0.4"),
    );
    response
}

pub(crate) async fn get<B: Backend>(State(app): State<Arc<App<B>>>) -> Response {
    page(&app)
}

/// The same page for a bearer that is the configured metrics token.
pub(crate) async fn public<B: Backend>(
    State(app): State<Arc<App<B>>>,
    Extension(ctx): Extension<RequestCtx>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let matches = bearer(&headers).is_ok_and(|token| {
        app.public_admin
            .as_ref()
            .is_some_and(|public| public.metrics_token_matches(token))
    });
    if matches {
        Ok(page(&app))
    } else {
        refused(&app, Some(&ctx), "metrics_token", "public", None);
        Err(Error::Unauthenticated.into())
    }
}
