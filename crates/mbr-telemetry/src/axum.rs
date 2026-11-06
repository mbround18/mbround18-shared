//! [`trace_layer`]: a `tower_http::trace::TraceLayer` that names spans `"{METHOD} {route}"` and
//! records the `OTel` HTTP semantic conventions (research R7, R8, R17).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, MatchedPath};
use http::header::HeaderName;
use http::{HeaderMap, Request, Response, Uri, Version};
use tower_http::classify::{ServerErrorsAsFailures, ServerErrorsFailureClass, SharedClassifier};
use tower_http::trace::{
    MakeSpan, OnBodyChunk, OnEos, OnFailure, OnRequest, OnResponse, TraceLayer,
};
use tracing::field::Empty;
use tracing::{Level, Span};

/// Target of the request span and its `request completed` / `request failed` events.
pub const TARGET: &str = "mbr_telemetry::http";

const DEFAULT_SKIP: &[&str] = &[
    "/healthz",
    "/readyz",
    "/health/live",
    "/health/ready",
    "/metrics",
];
const DEFAULT_REDACT: &[&str] = &["code", "state", "token", "access_token"];
/// Never recorded, even when listed in `record_headers`.
const FORBIDDEN_HEADERS: &[&str] = &[
    "authorization",
    "cookie",
    "set-cookie",
    "proxy-authorization",
];
const REDACTED: &str = "[redacted]";

/// The fully configured layer type returned by [`TraceLayerBuilder::finish`].
pub type HttpTraceLayer = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    MbrMakeSpan,
    NoOp,
    MbrOnResponse,
    NoOp,
    NoOp,
    MbrOnFailure,
>;

/// Start building the request trace layer with the hardened defaults from the contract.
#[must_use]
pub fn trace_layer() -> TraceLayerBuilder {
    TraceLayerBuilder::default()
}

/// Builder for [`HttpTraceLayer`]. Every setter has a safe default.
#[derive(Debug, Clone)]
pub struct TraceLayerBuilder {
    skip: HashSet<String>,
    redact: HashSet<String>,
    headers: Vec<HeaderName>,
    trust_forwarded: bool,
    access_log: bool,
}

impl Default for TraceLayerBuilder {
    fn default() -> Self {
        Self {
            skip: DEFAULT_SKIP.iter().map(|s| (*s).to_owned()).collect(),
            redact: DEFAULT_REDACT.iter().map(|s| (*s).to_owned()).collect(),
            headers: Vec::new(),
            trust_forwarded: false,
            access_log: true,
        }
    }
}

impl TraceLayerBuilder {
    /// Replace the set of exact paths that get no span and no event.
    #[must_use]
    pub fn skip_paths<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.skip = paths.into_iter().map(Into::into).collect();
        self
    }

    /// Add paths to the skip set.
    #[must_use]
    pub fn also_skip<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.skip.extend(paths.into_iter().map(Into::into));
        self
    }

    /// Replace the query keys whose values are recorded as `[redacted]`.
    #[must_use]
    pub fn redact_query_keys<I, S>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.redact = keys.into_iter().map(Into::into).collect();
        self
    }

    /// Record these request headers as `http.request.header.<name>` on the exported span.
    /// Credentials (`authorization`, `cookie`, `set-cookie`, `proxy-authorization`) and invalid
    /// names are dropped; in debug builds listing a credential is an assertion failure.
    ///
    /// Header names are not valid `tracing` field names, so these appear only on `OTel` spans
    /// (features `otlp-http` / `otlp-grpc`), not in console output.
    #[must_use]
    pub fn record_headers<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.headers = names
            .into_iter()
            .filter_map(|name| {
                let lower = name.as_ref().to_ascii_lowercase();
                let forbidden = FORBIDDEN_HEADERS.contains(&lower.as_str());
                debug_assert!(!forbidden, "refusing to record credential header `{lower}`");
                if forbidden {
                    return None;
                }
                HeaderName::from_bytes(lower.as_bytes()).ok()
            })
            .collect();
        self
    }

    /// Take `client.address` from the left-most `X-Forwarded-For` entry and `url.scheme` from
    /// `X-Forwarded-Proto`. Only enable behind a proxy you control: both headers are spoofable.
    #[must_use]
    pub const fn trust_forwarded_headers(mut self, trust: bool) -> Self {
        self.trust_forwarded = trust;
        self
    }

    /// Emit one `info!` "request completed" event per request (default `true`).
    #[must_use]
    pub const fn access_log(mut self, enabled: bool) -> Self {
        self.access_log = enabled;
        self
    }

    /// Build the layer.
    #[must_use]
    pub fn finish(self) -> HttpTraceLayer {
        let policy = Arc::new(Policy {
            skip: self.skip,
            redact: self.redact,
            headers: self.headers,
            trust_forwarded: self.trust_forwarded,
        });
        TraceLayer::new_for_http()
            .make_span_with(MbrMakeSpan { policy })
            .on_request(NoOp)
            .on_response(MbrOnResponse {
                access_log: self.access_log,
            })
            .on_body_chunk(NoOp)
            .on_eos(NoOp)
            .on_failure(MbrOnFailure)
    }
}

#[derive(Debug)]
struct Policy {
    skip: HashSet<String>,
    redact: HashSet<String>,
    /// Header names cannot be `tracing` fields, so they are set as `OTel` attributes only.
    #[cfg_attr(not(feature = "otlp"), allow(dead_code))]
    headers: Vec<HeaderName>,
    trust_forwarded: bool,
}

/// Creates the request span; see the contract for the field list.
#[derive(Debug, Clone)]
pub struct MbrMakeSpan {
    policy: Arc<Policy>,
}

impl<B> MakeSpan<B> for MbrMakeSpan {
    fn make_span(&mut self, request: &Request<B>) -> Span {
        let uri = request.uri();
        let path = uri.path();
        if self.policy.skip.contains(path) {
            return Span::none();
        }
        let method = request.method().as_str();
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str);
        let name = span_name(method, route);
        let headers = request.headers();

        let span = tracing::span!(
            target: TARGET,
            Level::INFO,
            "http.request",
            otel.name = %name,
            otel.kind = "server",
            http.request.method = method,
            http.route = Empty,
            url.path = path,
            url.query = Empty,
            url.scheme = scheme(uri, headers, self.policy.trust_forwarded),
            server.address = Empty,
            user_agent.original = Empty,
            client.address = Empty,
            network.protocol.version = protocol_version(request.version()),
            request_id = Empty,
            http.response.status_code = Empty,
            otel.status_code = Empty,
            latency_ms = Empty,
            error.type = Empty,
        );
        if let Some(route) = route {
            span.record("http.route", route);
        }
        if let Some(query) = uri.query().filter(|q| !q.is_empty()) {
            span.record("url.query", redact_query(query, &self.policy.redact));
        }
        if let Some(host) = header_str(headers, "host").map(host_part) {
            span.record("server.address", host);
        }
        if let Some(agent) = header_str(headers, "user-agent") {
            span.record("user_agent.original", agent);
        }
        if let Some(client) = client_address(request, self.policy.trust_forwarded) {
            span.record("client.address", client);
        }
        if let Some(id) = request.extensions().get::<mbr_errors::RequestId>() {
            span.record("request_id", id.as_str());
        }
        #[cfg(feature = "otlp")]
        {
            use tracing_opentelemetry::OpenTelemetrySpanExt as _;
            // A no-op when no OTel layer is installed (research R8).
            let _ = span.set_parent(crate::propagation::extract(headers));
            for name in &self.policy.headers {
                if let Some(value) = headers.get(name).and_then(|v| v.to_str().ok()) {
                    span.set_attribute(format!("http.request.header.{name}"), value.to_owned());
                }
            }
        }
        span
    }
}

/// Records status and latency, flags 5xx, and writes the access-log event.
#[derive(Debug, Clone, Copy)]
pub struct MbrOnResponse {
    access_log: bool,
}

impl<B> OnResponse<B> for MbrOnResponse {
    fn on_response(self, response: &Response<B>, latency: Duration, span: &Span) {
        if span.is_none() {
            return;
        }
        let status = response.status();
        let latency_ms = latency.as_secs_f64() * 1000.0;
        span.record("http.response.status_code", status.as_u16());
        span.record("latency_ms", latency_ms);
        if status.is_server_error() {
            span.record("otel.status_code", "ERROR");
            tracing::error!(target: TARGET, parent: span, status = status.as_u16(), "request failed");
        }
        if self.access_log {
            tracing::info!(
                target: TARGET,
                parent: span,
                status = status.as_u16(),
                latency_ms,
                "request completed"
            );
        }
    }
}

/// Marks transport-level failures; status failures are already handled by [`MbrOnResponse`].
#[derive(Debug, Clone, Copy, Default)]
pub struct MbrOnFailure;

impl OnFailure<ServerErrorsFailureClass> for MbrOnFailure {
    fn on_failure(&mut self, class: ServerErrorsFailureClass, _latency: Duration, span: &Span) {
        if let ServerErrorsFailureClass::Error(error) = class {
            span.record("otel.status_code", "ERROR");
            span.record("error.type", error.as_str());
        }
    }
}

/// Disables tower-http's default per-request, per-chunk and end-of-stream events.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoOp;

impl<B> OnRequest<B> for NoOp {
    fn on_request(&mut self, _: &Request<B>, _: &Span) {}
}

impl<B> OnBodyChunk<B> for NoOp {
    fn on_body_chunk(&mut self, _: &B, _: Duration, _: &Span) {}
}

impl OnEos for NoOp {
    fn on_eos(self, _: Option<&HeaderMap>, _: Duration, _: &Span) {}
}

fn span_name(method: &str, route: Option<&str>) -> String {
    format!("{method} {}", route.unwrap_or("unmatched"))
}

const fn protocol_version(version: Version) -> &'static str {
    match version {
        Version::HTTP_09 => "0.9",
        Version::HTTP_10 => "1.0",
        Version::HTTP_2 => "2",
        Version::HTTP_3 => "3",
        _ => "1.1",
    }
}

fn header_str<'h>(headers: &'h HeaderMap, name: &str) -> Option<&'h str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// `host[:port]` → `host`, keeping bracketed IPv6 literals whole.
fn host_part(host: &str) -> &str {
    if host.starts_with('[') {
        return host
            .split_once(']')
            .map_or(host, |(h, _)| &host[..=h.len()]);
    }
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

fn scheme<'a>(uri: &'a Uri, headers: &'a HeaderMap, trust_forwarded: bool) -> &'a str {
    if trust_forwarded && let Some(proto) = header_str(headers, "x-forwarded-proto") {
        return proto.split(',').next().unwrap_or(proto).trim();
    }
    uri.scheme_str().unwrap_or("http")
}

fn client_address<B>(request: &Request<B>, trust_forwarded: bool) -> Option<String> {
    if trust_forwarded
        && let Some(forwarded) = header_str(request.headers(), "x-forwarded-for")
        && let Some(first) = forwarded.split(',').next().map(str::trim)
        && !first.is_empty()
    {
        return Some(first.to_owned());
    }
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string())
}

/// Replace the value of every pair whose key is in `keys` with `[redacted]`, keeping order.
fn redact_query(query: &str, keys: &HashSet<String>) -> String {
    query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if keys.contains(key) => format!("{key}={REDACTED}"),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn redacts_listed_keys_in_place() {
        let redacted = redact_query("code=abc&foo=1&state=x", &keys(&["code", "state"]));
        assert_eq!(redacted, "code=[redacted]&foo=1&state=[redacted]");
        assert_eq!(
            redact_query("flag&code=1", &keys(&["code"])),
            "flag&code=[redacted]"
        );
        assert_eq!(redact_query("a=1", &keys(&[])), "a=1");
    }

    #[test]
    fn protocol_versions_map_to_semconv() {
        assert_eq!(protocol_version(Version::HTTP_10), "1.0");
        assert_eq!(protocol_version(Version::HTTP_11), "1.1");
        assert_eq!(protocol_version(Version::HTTP_2), "2");
        assert_eq!(protocol_version(Version::HTTP_3), "3");
    }

    #[test]
    fn span_names() {
        assert_eq!(span_name("GET", Some("/users/{id}")), "GET /users/{id}");
        assert_eq!(span_name("GET", None), "GET unmatched");
    }

    #[test]
    fn host_strips_port() {
        assert_eq!(host_part("example.com:8080"), "example.com");
        assert_eq!(host_part("example.com"), "example.com");
        assert_eq!(host_part("[::1]:8080"), "[::1]");
    }

    #[test]
    fn credential_headers_are_never_recorded() {
        let builder = trace_layer().record_headers(["X-Request-Id"]);
        assert_eq!(
            builder.headers,
            vec![HeaderName::from_static("x-request-id")]
        );
        assert_eq!(
            trace_layer().record_headers(["not a header"]).headers,
            Vec::<HeaderName>::new()
        );
    }

    #[test]
    #[should_panic(expected = "refusing to record credential header `authorization`")]
    fn listing_authorization_is_a_debug_assertion() {
        let _ = trace_layer().record_headers(["Authorization"]);
    }

    #[test]
    fn skip_setters() {
        let builder = trace_layer().also_skip(["/internal/ping"]);
        assert!(builder.skip.contains("/healthz"));
        assert!(builder.skip.contains("/internal/ping"));
        let builder = trace_layer().skip_paths(["/only"]);
        assert!(!builder.skip.contains("/healthz"));
        assert!(builder.skip.contains("/only"));
    }
}
