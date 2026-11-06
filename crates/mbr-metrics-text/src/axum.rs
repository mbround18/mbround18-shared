//! `GET /metrics` for axum (feature `axum`).

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use http::header::{CACHE_CONTROL, CONTENT_TYPE as CONTENT_TYPE_HEADER};

use crate::registry::Registry;

/// The content type Prometheus scrapers expect.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// Render the registry. Mount with [`metrics_router`] or directly on your own route.
pub async fn metrics_handler(State(registry): State<Arc<Registry>>) -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE_HEADER, CONTENT_TYPE),
            (CACHE_CONTROL, "no-store"),
        ],
        registry.render(),
    )
}

/// A router serving `GET /metrics`; other methods get `405`. Merge it into your app router.
///
/// ```
/// use std::sync::Arc;
/// use axum::Router;
/// use mbr_metrics_text::{Registry, axum::metrics_router};
///
/// let registry = Arc::new(Registry::new());
/// let app: Router = Router::new().merge(metrics_router(registry));
/// ```
pub fn metrics_router<S: Clone + Send + Sync + 'static>(registry: Arc<Registry>) -> Router<S> {
    Router::new()
        .route("/metrics", get(metrics_handler))
        .with_state(registry)
}
