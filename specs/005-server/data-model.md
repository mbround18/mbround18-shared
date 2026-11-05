# Data Model: HTTP Server, Hardening Layers and SPA Serving

Types referenced from other features are not redefined here: `ListenConfig`, `StaticDirConfig`, `StaticDirArgs`, `TlsConfig`, `Lookup`, `StartError` (002); `ApiError`, `RequestId`, `HealthChecks`, `Readiness`, `health_router` (003); `Guard`, `trace_layer` (004); `Registry` (004 mbr-metrics-text); `Clock`, `RandomSource`, `OsRandom` (003 mbr-testkit). All error enums are `#[non_exhaustive]`, derive `thiserror::Error` + `Debug`, and expose `pub fn code(&self) -> &'static str` (stable snake_case, used in logs and problem bodies).

## mbr-server

### `Accept` (trait)
```rust
pub trait Accept: Send + 'static {
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    fn accept(&self) -> impl Future<Output = io::Result<(Self::Io, SocketAddr)>> + Send;
    fn local_addr(&self) -> io::Result<SocketAddr>;
}
impl Accept for tokio::net::TcpListener { type Io = TcpStream; .. }
#[cfg(feature = "tls")] impl Accept for TlsListener { type Io = TlsStream<PrefixedIo<TcpStream>>; .. }
```
The `SocketAddr` is the client address as the server should see it (PROXY source when active).

### `ServeOptions`
| Field | Type | Default | Source |
|---|---|---|---|
| `header_read_timeout` | `Duration` | 10 s | builder |
| `drain_timeout` | `Duration` | 30 s | `SHUTDOWN_DRAIN_TIMEOUT` (integer seconds) via `from_lookup`, else builder |
| `health` | `Option<HealthRoutes>` | `None` | builder `.health(HealthRoutes)` |
| `telemetry` | `Option<mbr_telemetry::Guard>` | `None` | builder `.telemetry(Guard)` (feature `telemetry`) |
| `on_shutdown` | `Vec<Box<dyn FnOnce() + Send>>` | empty | `.on_shutdown(f)` |

`ServeOptions::default()`, `ServeOptions::from_lookup(&impl Lookup) -> Result<Self, ServeError>` (only `drain_timeout`; invalid → `ServeError::InvalidOption`). Builder methods are `self -> Self`.

### `HealthRoutes` (feature `health`, default)
```rust
pub struct HealthRoutes { router: Router, serving: Readiness }   // fields private
impl HealthRoutes {
    pub fn new(checks: HealthChecks) -> Self;      // adds hard check "serving" (Readiness flag), builds mbr_health::health_router
    pub fn router(&self) -> Router;                // for callers who merge it themselves
}
```
State machine for `serving`: `false` at construction → `true` after the listener is accepting (before `serve_with` logs "listening") → `false` as the first shutdown step.

### Functions
```rust
pub async fn serve<A: Accept>(listener: A, router: Router, shutdown: impl Future<Output = ()> + Send) -> Result<(), ServeError>;
pub async fn serve_with<A: Accept>(listener: A, router: Router, shutdown: impl Future<Output = ()> + Send, opts: ServeOptions) -> Result<(), ServeError>;
pub fn shutdown_signal() -> impl Future<Output = ()> + Send;
pub fn install_crypto_provider();                  // idempotent; no-op without `tls`
pub async fn spawn(router: Router) -> Result<ServerHandle, ServeError>;
pub async fn spawn_with(router: Router, opts: ServeOptions) -> Result<ServerHandle, ServeError>;
```

### `ServerHandle`
```rust
pub struct ServerHandle { addr: SocketAddr, shutdown_tx: Option<oneshot::Sender<()>>, task: JoinHandle<Result<(), ServeError>> }
impl ServerHandle {
    pub fn addr(&self) -> SocketAddr;
    pub fn url(&self, path: &str) -> String;       // "http://127.0.0.1:{port}{path}"
    pub async fn shutdown(self) -> Result<(), ServeError>;
}
impl Drop for ServerHandle { /* abort task if shutdown() was not called */ }
```

### `AcceptBackoff` (pub(crate), pure)
`new() -> Self`, `on_error(&mut self, err: &io::Error) -> Option<Duration>` (`None` = continue immediately), `on_success(&mut self)`. Delays: 10, 20, 40, … capped 1000 ms.

### `ServeError`
| Variant | Fields | `code()` | When |
|---|---|---|---|
| `Bind` | `addr: SocketAddr, source: io::Error` | `bind` | `spawn` cannot bind |
| `LocalAddr` | `source: io::Error` | `local_addr` | listener has no local address |
| `InvalidOption` | `name: &'static str, value: String, reason: String` | `invalid_option` | `SHUTDOWN_DRAIN_TIMEOUT` unparsable |
| `Join` | `source: tokio::task::JoinError` | `join` | spawned server task panicked/aborted |

`impl From<ServeError> for mbr_config::StartError` → `StartError::Bind` for `Bind`/`LocalAddr` (exit 3), `StartError::Config` for `InvalidOption` (exit 2), `StartError::Runtime` otherwise (exit 1).

### TLS (feature `tls`)
```rust
pub struct TlsAcceptorConfig {           // all fields private; builder
    cert_chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>,
    alpn: Vec<Vec<u8>>,                  // default [h2, http/1.1]
    handshake_timeout: Duration,         // 10 s
    max_concurrent_handshakes: usize,    // 1024
    proxy_protocol_trusted: Vec<IpNet>,  // empty = PROXY disabled
}
impl TlsAcceptorConfig {
    pub fn from_pem_files(cert: &Path, key: &Path) -> Result<Self, TlsError>;
    pub fn from_pem(cert_pem: &[u8], key_pem: &[u8]) -> Result<Self, TlsError>;
    pub fn from_config(cfg: &mbr_config::TlsConfig) -> Result<Self, TlsError>;   // reads files, copies proxy_protocol_trusted
    pub fn alpn(self, protocols: impl IntoIterator<Item = &'static [u8]>) -> Self;
    pub fn handshake_timeout(self, d: Duration) -> Self;
    pub fn max_concurrent_handshakes(self, n: usize) -> Self;
    pub fn proxy_protocol_trusted(self, nets: Vec<IpNet>) -> Self;
    pub fn build(self) -> Result<Arc<rustls::ServerConfig>, TlsError>;  // TLS 1.3 only
}
pub struct TlsListener { inner: TcpListener, acceptor: TlsAcceptor, permits: Arc<Semaphore>, handshake_timeout: Duration, trusted: Arc<[IpNet]> }
impl TlsListener {
    pub fn new(listener: TcpListener, config: TlsAcceptorConfig) -> Result<Self, TlsError>;
    pub async fn bind(addr: SocketAddr, config: TlsAcceptorConfig) -> Result<Self, TlsError>;
}
pub struct RedirectListener { .. }
impl RedirectListener {
    pub async fn bind(addr: SocketAddr) -> Result<Self, TlsError>;
    pub async fn serve(self, shutdown: impl Future<Output = ()> + Send) -> Result<(), ServeError>;  // 308 → https://{host}{path}
}
```
`TlsListener::accept` sequence per connection: permit → `[PROXY: peer in trusted? read v2 header (timeout)]` → `acceptor.accept(io)` (same timeout budget) → yield `(stream, client_addr)`. Any failure logs `debug!` and the connection is dropped; the accept loop keeps running (failures are not `io::Error`s surfaced to `serve`).

#### `ProxyHeader` / parser (`tls::proxy`, pub for tests)
```rust
pub enum ProxyHeader { Proxy { src: SocketAddr, dst: SocketAddr }, Local }
pub enum Parsed { Complete { header: ProxyHeader, consumed: usize }, Incomplete { need: usize } }
pub fn parse_v2(buf: &[u8]) -> Result<Parsed, ProxyError>;
#[non_exhaustive] pub enum ProxyError { BadSignature, V1NotSupported, BadVersion(u8), Unsupported { family: u8, protocol: u8 }, TooLong(usize) }
```

### `TlsError`
| Variant | Fields | `code()` |
|---|---|---|
| `ReadCert` | `path: PathBuf, source: io::Error` | `tls_read_cert` |
| `ReadKey` | `path: PathBuf, source: io::Error` | `tls_read_key` |
| `ParsePem` | `what: &'static str, source: rustls_pki_types::pem::Error` | `tls_parse_pem` |
| `NoCertificates` | — | `tls_no_certificates` |
| `Rustls` | `source: rustls::Error` | `tls_config` |
| `Bind` | `addr: SocketAddr, source: io::Error` | `tls_bind` |
| `Proxy` | `source: ProxyError` | `tls_proxy` |

`From<TlsError> for StartError` → `Config` (exit 2) except `Bind` → `Bind` (exit 3).

## mbr-server-layers

### `Hardening`
```rust
pub struct Hardening {   // private fields; Clone
    body_limit: Option<usize>,                 // Some(4 MiB)
    concurrency_limit: usize,                  // 1024
    timeout: Option<Duration>,                 // Some(30 s)
    timeout_status: StatusCode,                // 408; only 408/503/504 accepted
    metrics: Option<Arc<Registry>>,
    trace: bool,                               // true
    security_headers: Option<SecurityHeaders>, // Some(default)
    compression: bool,                         // true (gzip, br; min 1 KiB)
    request_id: Option<Arc<dyn RandomSource>>, // Some(OsRandom)
    cors: Option<CorsConfig>,                  // None unless env
    origin_policy: Option<Arc<dyn OriginPolicy>>, // Some(SameOriginForMutations::default())
    rate_limit: Option<RateLimitConfig>,       // None
}
impl Hardening {
    pub fn from_env() -> Result<Self, HardeningError>;              // Lookup = process env
    pub fn from_lookup(l: &impl Lookup) -> Result<Self, HardeningError>;
    pub fn apply<S: Clone + Send + Sync + 'static>(self, router: Router<S>) -> Router<S>;
    // builders (self -> Self): body_limit, disable_body_limit, concurrency_limit, timeout, timeout_status (Result<Self, HardeningError>),
    // metrics, disable_trace, security_headers, disable_security_headers, disable_compression, request_id_source, disable_request_id,
    // cors, origin_policy, disable_origin_gate, rate_limit
}
impl Default for Hardening
```
Env read by `from_lookup`: `BODY_LIMIT_BYTES`, `CONCURRENCY_LIMIT`, `REQUEST_TIMEOUT_SECS`, `REQUEST_TIMEOUT_STATUS`, `CORS_ALLOWED_ORIGINS` | `FRONTEND_URL`, `HSTS`, `CSP` (full header value override), `RATE_LIMIT_RPS` + `RATE_LIMIT_BURST` (both required to enable).

### Layer ordering (outer → inner) produced by `apply`
```
request ─▶ BodyLimitLayer (413 on Content-Length; Limited body)
        ─▶ HandleErrorLayer ┐
        ─▶   LoadShedLayer  │ 503 Overloaded + Retry-After: 2
        ─▶   ConcurrencyLimitLayer(1024)
        ─▶   [RateLimitLayer]      429 + Retry-After            (opt-in)
        ─▶   TimeoutLayer(30 s) ┘ 408 (configurable 503/504)
        ─▶ RequestMetricsLayer (http_requests_total, http_request_duration_seconds)
        ─▶ mbr_telemetry::trace_layer (one span per request; records status)
        ─▶ SecurityHeadersLayer (if-not-present)
        ─▶ CompressionLayer (gzip, br; skips < 1 KiB and image/*)
        ─▶ RequestIdLayer (x-request-id generated; RequestId extension)
        ─▶ [CorsLayer]                                            (only when configured)
        ─▶ OriginGateLayer<SameOriginForMutations> (403 / 415)
        ─▶ Router (handlers; ApiError bodies carry requestId)
```
Consequence recorded in the contract: a 503/408 produced above `RequestIdLayer` has no `x-request-id` and no `requestId` in its body; the trace span still records the status.

### Per-layer configuration types
```rust
pub struct BodyLimitLayer { limit: usize }                  // new(limit)
pub struct RequestIdLayer<R: RandomSource = OsRandom> { random: Arc<R> }   // new(), with_source(R)
pub struct SecurityHeaders { headers: BTreeMap<HeaderName, HeaderValue>, csp: Option<Csp> }
impl SecurityHeaders { pub fn new() -> Self /* defaults */; pub fn set(self, name, value) -> Self; pub fn unset(self, name) -> Self; pub fn csp(self, Csp) -> Self; pub fn hsts(self, enabled: bool) -> Self; }
pub struct Csp { directives: BTreeMap<&'static str, Vec<String>>, report_only: bool }
impl Csp { pub fn strict() -> Self /* default */; pub fn directive(self, name: &'static str, sources: impl IntoIterator<Item = impl Into<String>>) -> Self;
           pub fn script_src / style_src / connect_src / img_src / font_src / frame_ancestors(..) -> Self; pub fn report_only(self, bool) -> Self;
           pub fn header_name(&self) -> HeaderName; pub fn header_value(&self) -> HeaderValue; }
pub struct CorsConfig { origins: Vec<Origin>, credentials: bool /* true */, max_age: Duration /* 600 s */ }
impl CorsConfig { pub fn new(origins: impl IntoIterator<Item = Origin>) -> Self; pub fn from_lookup(&impl Lookup) -> Result<Option<Self>, HardeningError>; pub fn layer(&self) -> CorsLayer; }
pub struct Origin(http::HeaderValue);  // scheme://host[:port]; FromStr → HardeningError::InvalidOrigin
pub trait OriginPolicy: Send + Sync + 'static { fn check(&self, parts: &http::request::Parts, ctx: &OriginContext) -> Decision; }
pub struct OriginContext { pub allowed_origins: Arc<[Origin]>, pub host: Option<http::uri::Authority> }
pub enum Decision { Allow, Reject(ApiError) }
pub struct SameOriginForMutations { pub require_json: bool /* true */, pub exempt_paths: Vec<String> }
pub struct RequestMetricsLayer { registry: Arc<Registry>, requests: Counter, duration: Histogram }   // new(Arc<Registry>) -> Result<Self, MetricsError>
```

### Rate limit (feature `rate-limit`)
```rust
pub struct RateLimitConfig { pub rps: f64, pub burst: u32, pub max_keys: usize /* 10_000 */ }
pub trait KeyExtractor: Send + Sync + 'static { fn key(&self, parts: &http::request::Parts) -> Option<Key>; }
pub type Key = Arc<str>;
pub struct IpKey;                       // ConnectInfo<SocketAddr> ip
pub struct HeaderKey(pub HeaderName);
pub struct RateLimitLayer<K: KeyExtractor = IpKey, C: Clock = SystemClock> { cfg: RateLimitConfig, keys: K, clock: Arc<C>, buckets: Arc<Mutex<LruCache<Key, TokenBucket>>> }
impl RateLimitLayer { pub fn new(cfg: RateLimitConfig) -> Self; pub fn with_key<K2>(self, K2) -> RateLimitLayer<K2, C>; pub fn with_clock<C2>(self, Arc<C2>) -> RateLimitLayer<K, C2>; }
pub(crate) struct TokenBucket { capacity: u32, refill_per_sec: f64, tokens: f64, last: Instant }
impl TokenBucket { fn try_take(&mut self, now: Instant) -> Result<(), Duration /* retry after */> }
```

### `HardeningError`
| Variant | Fields | `code()` |
|---|---|---|
| `InvalidEnv` | `name: &'static str, value: String, reason: String` | `invalid_env` |
| `InvalidOrigin` | `value: String` | `invalid_origin` |
| `WildcardWithCredentials` | — | `cors_wildcard_with_credentials` |
| `InvalidTimeoutStatus` | `status: u16` | `invalid_timeout_status` |
| `InvalidCsp` | `reason: String` | `invalid_csp` |
| `Metrics` | `source: mbr_metrics_text::MetricsError` | `metrics_registration` |

`From<HardeningError> for StartError` → `Config` (exit 2).

## mbr-spa

```rust
pub struct StaticSite {   // Clone
    dir: Arc<Path>,                       // canonical
    api_prefixes: Arc<[String]>,          // ["/api","/graphql","/auth","/healthz","/readyz","/metrics"]
    immutable_prefixes: Arc<[String]>,    // ["/assets/"]
    other_max_age: Duration,              // 3600 s
}
impl StaticSite {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, SiteError>;
    pub fn from_config(cfg: &mbr_config::StaticDirConfig) -> Result<Self, SiteError>;
    #[cfg(feature = "clap")] pub fn from_args(args: &mbr_config::StaticDirArgs) -> Result<Self, SiteError>;
    #[cfg(feature = "clap")] pub fn try_from_args(args: &mbr_config::StaticDirArgs) -> Result<Option<Self>, SiteError>; // None when default dir absent
    pub fn api_prefixes(self, prefixes: impl IntoIterator<Item = impl Into<String>>) -> Self;
    pub fn immutable_prefixes(self, ..) -> Self;
    pub fn other_max_age(self, Duration) -> Self;
    pub fn into_service(self) -> SiteService;     // tower::Service<Request<Body>, Response = Response, Error = Infallible> + Clone
    pub fn dir(&self) -> &Path;
}
pub(crate) enum Resolution { MethodNotAllowed, Forbidden /* → 404 */, ApiNotFound, File(PathBuf), Html(PathBuf, StatusCode) }
pub(crate) fn classify(path: &str, api_prefixes: &[String]) -> PathClass  // pure: Hidden | Traversal | Api | Asset(ext) | Extensionless
```

### `SiteError`
| Variant | Fields | `code()` |
|---|---|---|
| `NotADirectory` | `path: PathBuf` | `static_dir_not_a_directory` |
| `MissingIndex` | `path: PathBuf` | `static_dir_missing_index` |
| `Io` | `path: PathBuf, source: io::Error` | `static_dir_io` |
| `InvalidPrefix` | `value: String` | `static_dir_invalid_prefix` (must start with `/`) |

`From<SiteError> for StartError` → `Config` (exit 2).

## Lifecycle: `serve_with`
```
bind/accept ready ──▶ serving=true ──▶ info!("listening", addr, tls, drain_timeout)
     │ loop: accept → spawn conn (graceful.watch) ; AcceptBackoff on error
     ▼ shutdown future resolves
serving=false ──▶ stop accepting ──▶ graceful.shutdown() ⏱ drain_timeout ──▶ on_shutdown hooks ──▶ telemetry.shutdown().await ──▶ Ok(())
                                        └ timeout: warn!(remaining) and drop
```
