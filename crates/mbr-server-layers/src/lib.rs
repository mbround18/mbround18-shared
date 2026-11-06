//! Hardening middleware for axum: body limits, load shedding, timeouts, request ids, security
//! headers, compression, CORS, a same-origin gate and request metrics, applied in one fixed order.
//!
//! ```
//! use axum::{Router, routing::get};
//! use mbr_server_layers::Hardening;
//!
//! let app: Router = Hardening::new().apply(Router::new().route("/", get(|| async { "ok" })));
//! ```

mod body_limit;
mod compression;
mod cors;
mod error;
mod hardening;
mod headers;
mod metrics;
mod origin;
pub mod overload;
#[cfg(feature = "rate-limit")]
mod rate_limit;
mod request_id;
mod util;

pub use body_limit::{BodyLimit, BodyLimitLayer, PAYLOAD_TOO_LARGE};
pub use compression::{CompressWhen, MIN_SIZE as COMPRESSION_MIN_SIZE, compression_layer};
pub use cors::{CORS_ALLOWED_ORIGINS, CorsConfig, FRONTEND_URL, Origin};
pub use error::HardeningError;
pub use hardening::{
    BODY_LIMIT_BYTES, CONCURRENCY_LIMIT, CSP, DEFAULT_BODY_LIMIT, DEFAULT_CONCURRENCY_LIMIT,
    DEFAULT_REQUEST_TIMEOUT, HSTS, Hardening, RATE_LIMIT_BURST, RATE_LIMIT_RPS,
    REQUEST_TIMEOUT_SECS, REQUEST_TIMEOUT_STATUS,
};
pub use headers::{Csp, HSTS_VALUE, SecurityHeaders, SecurityHeadersLayer, SecurityHeadersService};
pub use metrics::{RequestMetrics, RequestMetricsLayer, SKIPPED_PATHS as METRICS_SKIPPED_PATHS};
pub use origin::{
    CROSS_SITE_REQUEST, Decision, JSON_REQUIRED, ORIGIN_NOT_ALLOWED, OriginContext, OriginGate,
    OriginGateLayer, OriginPolicy, SameOriginForMutations,
};
#[cfg(feature = "rate-limit")]
pub use rate_limit::{
    DEFAULT_MAX_KEYS, HeaderKey, IpKey, Key, KeyExtractor, RATE_LIMITED, RateLimit,
    RateLimitConfig, RateLimitLayer,
};
pub use request_id::{RequestIdLayer, RequestIdService, X_REQUEST_ID};
