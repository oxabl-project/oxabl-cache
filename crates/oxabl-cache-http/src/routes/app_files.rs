//! `GET /app/…`: the web dashboard's files. These routes sit outside the API
//! envelope: their answers are pages, not JSON, and carry their own caching.

use crate::app::{App, Backend};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use std::sync::Arc;

fn absent() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

async fn root<B: Backend>(State(app): State<Arc<App<B>>>) -> Response {
    app.dashboard
        .as_ref()
        .map_or_else(absent, |dashboard| dashboard.root_redirect())
}

async fn index<B: Backend>(State(app): State<Arc<App<B>>>) -> Response {
    app.dashboard
        .as_ref()
        .map_or_else(absent, |dashboard| dashboard.serve(""))
}

async fn file<B: Backend>(State(app): State<Arc<App<B>>>, Path(path): Path<String>) -> Response {
    app.dashboard
        .as_ref()
        .map_or_else(absent, |dashboard| dashboard.serve(&path))
}

/// The dashboard's routes.
pub(crate) fn router<B: Backend>(app: Arc<App<B>>) -> Router {
    Router::new()
        .route("/app", get(root::<B>))
        .route("/app/", get(index::<B>))
        .route("/app/{*path}", get(file::<B>))
        .with_state(app)
}
