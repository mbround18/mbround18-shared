//! [`RequestMetricsLayer`]: `http_requests_total` and `http_request_duration_seconds` by
//! `method` and `status_class`, probe and metrics paths excluded.

use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use axum::extract::Request;
use axum::response::Response;
use mbr_metrics_text::{Bounds, Buckets, Counter, Histogram, MetricsError, Registry};
use tower::{Layer, Service};

use crate::util::{BoxFuture, take_ready};

const METHODS: &[&str] = &[
    "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE", "CONNECT",
];
const CLASSES: &[&str] = &["1xx", "2xx", "3xx", "4xx", "5xx"];
const BOUNDS: Bounds = &[("method", METHODS), ("status_class", CLASSES)];

/// Paths that are never counted.
pub const SKIPPED_PATHS: &[&str] = &[
    "/healthz",
    "/readyz",
    "/livez",
    "/metrics",
    "/health/live",
    "/health/ready",
];

/// Records request count and latency into an `mbr-metrics-text` registry.
#[derive(Clone, Debug)]
pub struct RequestMetricsLayer {
    requests: Arc<Counter>,
    duration: Arc<Histogram>,
}

impl RequestMetricsLayer {
    /// Register the two families on `registry`.
    ///
    /// # Errors
    /// [`MetricsError::DuplicateName`] if the families already exist there.
    pub fn new(registry: &Registry) -> Result<Self, MetricsError> {
        Ok(Self {
            requests: registry.counter(
                "http_requests_total",
                "HTTP requests served, by method and status class.",
                BOUNDS,
            )?,
            duration: registry.histogram(
                "http_request_duration_seconds",
                "HTTP request latency in seconds, by method and status class.",
                BOUNDS,
                Buckets::latency(),
            )?,
        })
    }

    fn record(&self, method: &str, status: u16, elapsed: std::time::Duration) {
        let Some(method) = METHODS.iter().find(|m| **m == method) else {
            return;
        };
        let class = match status / 100 {
            1 => "1xx",
            2 => "2xx",
            3 => "3xx",
            4 => "4xx",
            _ => "5xx",
        };
        if let Ok(handle) = self.requests.with(&[method, class]) {
            handle.inc();
        }
        if let Ok(handle) = self.duration.with(&[method, class]) {
            handle.observe_duration(elapsed);
        }
    }
}

impl<S> Layer<S> for RequestMetricsLayer {
    type Service = RequestMetrics<S>;

    fn layer(&self, inner: S) -> Self::Service {
        RequestMetrics {
            inner,
            layer: self.clone(),
        }
    }
}

/// Service produced by [`RequestMetricsLayer`].
#[derive(Clone, Debug)]
pub struct RequestMetrics<S> {
    inner: S,
    layer: RequestMetricsLayer,
}

impl<S> Service<Request> for RequestMetrics<S>
where
    S: Service<Request, Response = Response> + Clone + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = S::Error;
    type Future = BoxFuture<Result<Response, S::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        let mut inner = take_ready(&mut self.inner);
        if SKIPPED_PATHS.contains(&req.uri().path()) {
            return Box::pin(async move { inner.call(req).await });
        }
        let layer = self.layer.clone();
        let method = req.method().as_str().to_owned();
        let start = Instant::now();
        Box::pin(async move {
            let response = inner.call(req).await?;
            layer.record(&method, response.status().as_u16(), start.elapsed());
            Ok(response)
        })
    }
}
