# Data Model: Telemetry and Text Metrics

All public types are `#[non_exhaustive]` where they are enums or error types; structs with public fields use builders. `Debug` on `TelemetryConfig` redacts nothing today (no secrets) but the `headers: BTreeMap<String, SecretString>` field reserved for OTLP auth is redacted via `SecretString`'s own `Debug`.

## mbr-telemetry

### TelemetryConfig
```rust
#[derive(Clone, Debug)]
pub struct TelemetryConfig {
    pub service_name: String,                 // default: "unknown_service"
    pub service_version: Option<String>,      // builder: .service_version(env!("CARGO_PKG_VERSION"))
    pub environment: String,                  // <PREFIX>_ENV, default "development"
    pub endpoint: Option<url::Url>,           // OTEL_EXPORTER_OTLP_ENDPOINT
    pub signal_endpoints: SignalEndpoints,    // OTEL_EXPORTER_OTLP_{TRACES,METRICS,LOGS}_ENDPOINT
    pub protocol: Protocol,                   // default HttpProtobuf
    pub headers: BTreeMap<String, SecretString>, // OTEL_EXPORTER_OTLP_HEADERS (k=v,...), redacted
    pub log_format: LogFormat,                // default Text
    pub log_filter: Option<String>,           // <PREFIX>_LOG, then RUST_LOG, then "info"
    pub log_sink: LogSink,                    // default Stderr
    pub sampler: Option<String>,              // OTEL_TRACES_SAMPLER
    pub sampler_arg: Option<f64>,             // OTEL_TRACES_SAMPLER_ARG
    pub resource_attributes: BTreeMap<String, String>, // OTEL_RESOURCE_ATTRIBUTES, decoded
    pub signals: Signals,                     // default all true; OTEL_SDK_DISABLED → all false
    pub require_private_endpoint: bool,       // <PREFIX>_OTEL_REQUIRE_PRIVATE
    pub metrics_interval: Duration,           // OTEL_METRIC_EXPORT_INTERVAL ms, default 60 s
}

impl Default for TelemetryConfig { /* values above, endpoint None */ }

impl TelemetryConfig {
    pub fn builder() -> TelemetryConfigBuilder;
    pub fn into_builder(self) -> TelemetryConfigBuilder;         // from_env(..).into_builder().service_version(..).finish()
    pub fn from_env(prefix: &str) -> Self;                       // ProcessEnv lookup
    pub fn from_lookup(prefix: &str, lookup: &impl mbr_config::Lookup) -> Self;
    pub fn exporting(&self) -> bool;                             // endpoint.is_some() && any signal
    pub fn validate(&self) -> Result<(), TelemetryError>;        // private-endpoint rule (StdResolver)
    pub fn validate_with(&self, resolver: &dyn Resolver) -> Result<(), TelemetryError>;
}
impl mbr_config::Validate for TelemetryConfig { fn validate(&self) -> Result<(), mbr_config::ConfigError> } // maps TelemetryError → ConfigError::Invalid

#[cfg(feature = "config-clap")]
impl From<mbr_config::OtelArgs> for TelemetryConfig {}
```

`TelemetryConfigBuilder` (owned, chainable): `service_name`, `service_version`, `environment`, `endpoint(Url)`, `protocol`, `log_format`, `log_filter`, `log_sink`, `sampler(name, arg)`, `resource_attribute(k, v)`, `signals(Signals)`, `require_private_endpoint(bool)`, `header(name, SecretString)`, `metrics_interval(Duration)`, `finish() -> TelemetryConfig`. `TelemetryConfig::builder().finish()` equals `Default::default()`.

### Enums
```rust
#[non_exhaustive] pub enum Protocol { HttpProtobuf, Grpc }        // FromStr: "http/protobuf" | "grpc"; "http/json" → Err
#[non_exhaustive] pub enum LogFormat { Text, Json }                // FromStr: "text" | "json" (case-insensitive)
#[non_exhaustive] pub enum LogSink { Stderr, Stdout, Writer(MakeWriterFn) }   // MakeWriterFn = Arc<dyn Fn() -> Box<dyn Write + Send> + Send + Sync>
pub struct Signals { pub traces: bool, pub metrics: bool, pub logs: bool }  // Default: all true
pub struct SignalEndpoints { pub traces: Option<Url>, pub metrics: Option<Url>, pub logs: Option<Url> }
```

### TelemetryError
```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TelemetryError {
    #[error("telemetry exporter for {signal} could not be built: {source}")]
    Exporter { signal: &'static str, #[source] source: Box<dyn Error + Send + Sync> },   // code: exporter
    #[error("{variable} is not a valid endpoint URL: {reason}")]
    InvalidEndpoint { variable: &'static str, reason: String },                          // code: invalid_endpoint
    #[error("OTLP endpoint {host} resolves to public address {address}; refused because {flag}=true")]
    PublicEndpoint { host: String, address: IpAddr, flag: String },                      // code: public_endpoint
    #[error("telemetry already initialised in this process")]
    AlreadyInitialised,                                                                   // code: already_initialised
    #[error("no tokio runtime detected; OTLP export disabled")]
    NoRuntime,                                                                            // code: no_runtime
    #[error("{feature} requested but the crate was built without the `{cargo_feature}` feature")]
    FeatureNotCompiled { feature: &'static str, cargo_feature: &'static str },            // code: feature_not_compiled
}
impl TelemetryError { pub fn code(&self) -> &'static str; }
pub type Result<T, E = TelemetryError> = core::result::Result<T, E>;
```

### init / Guard
```rust
pub fn init(config: TelemetryConfig) -> Guard;                       // never fails; degrades with one warn!
pub fn try_init(config: TelemetryConfig) -> Result<Guard>;           // Err(AlreadyInitialised | NoRuntime | Exporter | InvalidEndpoint | PublicEndpoint)
pub fn is_exporting() -> bool;                                       // static AtomicBool, informational

#[must_use = "dropping the Guard flushes telemetry; bind it to `_guard`"]
pub struct Guard { /* providers: Option<Providers>, flushed: bool, scoped: Option<tracing::subscriber::DefaultGuard>, exporting: bool */ }
impl Guard {
    pub fn noop() -> Guard;
    pub fn exporting(&self) -> bool;
    pub async fn shutdown(self);                                      // spawn_blocking(shutdown_with_timeout(5s)); idempotent
    pub fn force_flush(&self);                                        // provider force_flush, best effort
}
impl Drop for Guard { /* R3 semantics */ }

// internal
struct Providers { tracer: Option<SdkTracerProvider>, meter: Option<SdkMeterProvider>, logger: Option<SdkLoggerProvider> }
static INIT: AtomicBool; static EXPORTING: AtomicBool; static PANIC_HOOK: Once;
```

### Propagation (feature `otlp-http` or `otlp-grpc`)
```rust
pub fn inject(headers: &mut http::HeaderMap);                        // current tracing span context → traceparent/tracestate/baggage
pub fn inject_context(cx: &opentelemetry::Context, headers: &mut http::HeaderMap);
pub fn extract(headers: &http::HeaderMap) -> opentelemetry::Context;
pub fn inject_metadata(md: &mut tonic::metadata::MetadataMap);       // feature otlp-grpc only
```

### Resolver / private check
```rust
pub trait Resolver: Send + Sync { fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>>; }
pub struct StdResolver;                                              // ToSocketAddrs
pub fn is_private(addr: IpAddr) -> bool;
```

### TraceLayerBuilder (feature `axum`)
```rust
pub fn trace_layer() -> TraceLayerBuilder;
pub struct TraceLayerBuilder { skip: HashSet<String>, redact_keys: HashSet<String>, record_headers: Vec<HeaderName>, trust_forwarded: bool, level: tracing::Level }
impl TraceLayerBuilder {
    pub fn skip_paths<I, S>(self, paths: I) -> Self where I: IntoIterator<Item = S>, S: Into<String>;   // replaces default list
    pub fn also_skip<I, S>(self, paths: I) -> Self;                                                   // extends
    pub fn redact_query_keys<I, S>(self, keys: I) -> Self;                                            // default code,state,token,access_token
    pub fn record_headers<I, S>(self, names: I) -> Self;                                              // default none; authorization/cookie never
    pub fn trust_forwarded_headers(self, yes: bool) -> Self;                                          // default false
    pub fn finish(self) -> HttpTraceLayer;
}
pub type HttpTraceLayer = tower_http::trace::TraceLayer<
    tower_http::classify::SharedClassifier<tower_http::classify::ServerErrorsAsFailures>,
    MbrMakeSpan, NoOp, MbrOnResponse, NoOp, NoOp, MbrOnFailure>;
#[derive(Clone)] pub struct MbrMakeSpan { /* Arc<Policy> */ }
#[derive(Clone)] pub struct MbrOnResponse;
#[derive(Clone)] pub struct MbrOnFailure;
```

### testing (feature `otlp-http` or `otlp-grpc`)
```rust
pub fn in_memory() -> TestTelemetry;
pub struct TestTelemetry { pub guard: Guard, pub spans: SpanSink, pub logs: LogSink }
impl SpanSink { pub fn finished(&self) -> Vec<SpanData>; pub fn named(&self, name: &str) -> Vec<SpanData>; pub fn clear(&self); }
impl LogSink  { pub fn records(&self) -> Vec<LogRecord>; pub fn clear(&self); }
```

### TextMetricsBridge (feature `metrics-text`)
```rust
pub struct TextMetricsBridge { /* instruments kept alive */ }
impl TextMetricsBridge { pub fn register(registry: &Arc<mbr_metrics_text::Registry>, meter: &opentelemetry::metrics::Meter) -> TextMetricsBridge; }
```

## mbr-metrics-text

### Labels
```rust
pub type LabelNames = &'static [&'static str];
pub type Bounds = &'static [(&'static str, &'static [&'static str])];   // (label name, allowed values)
pub trait LabelValue: Copy + Send + Sync + 'static {
    const NAMES: LabelNames;                      // label names in order
    fn values(&self) -> Vec<&'static str>;        // one value per name
    fn all() -> Vec<Self>;                        // for eager series creation / bridge
}
pub(crate) fn escape_label(v: &str, out: &mut String);  // \\ \" \n per exposition format
```

### Registry
```rust
pub struct Registry { collectors: RwLock<Vec<Arc<dyn Collector>>> }
impl Registry {
    pub fn new() -> Self;
    pub fn register<C: Collector + 'static>(&self, c: Arc<C>) -> Result<(), MetricsError>;   // DuplicateName
    pub fn counter(&self, name: &'static str, help: &'static str, bounds: Bounds) -> Result<Arc<Counter>, MetricsError>;   // convenience: construct + register
    pub fn gauge(&self, ...) -> Result<Arc<Gauge>, MetricsError>;
    pub fn histogram(&self, name, help, bounds, buckets: Buckets) -> Result<Arc<Histogram>, MetricsError>;
    pub fn render(&self) -> String;
    pub fn render_into(&self, w: &mut impl core::fmt::Write) -> core::fmt::Result;
    pub fn snapshot(&self) -> Vec<Family>;        // for the OTel bridge
}
impl Default for Registry {}
pub trait Collector: Send + Sync { fn name(&self) -> &'static str; fn help(&self) -> &'static str; fn kind(&self) -> Kind; fn collect(&self) -> Vec<Sample>; }
pub enum Kind { Counter, Gauge, Histogram }
pub struct Family { pub name: &'static str, pub help: &'static str, pub kind: Kind, pub samples: Vec<Sample> }
pub struct Sample { pub suffix: &'static str /* "", "_bucket", "_sum", "_count" */, pub labels: Vec<(&'static str, &'static str)>, pub value: SampleValue }
pub enum SampleValue { U64(u64), I64(i64), F64(f64) }
```

### Counter / Gauge / Histogram
```rust
pub struct Counter { name, help, bounds: Bounds, series: RwLock<BTreeMap<Vec<&'static str>, Arc<AtomicU64>>> }
impl Counter {
    pub fn bounded(name: &'static str, help: &'static str, bounds: Bounds) -> Counter;
    pub fn unlabelled(name: &'static str, help: &'static str) -> Counter;
    pub fn with(&self, values: &[&str]) -> Result<CounterHandle, MetricsError>;   // UnknownLabel / LabelArity
    pub fn inc(&self);                                   // unlabelled only; debug_assert on labelled
    pub fn add(&self, n: u64);
}
#[derive(Clone)] pub struct CounterHandle(Arc<AtomicU64>); impl CounterHandle { pub fn inc(&self); pub fn add(&self, n: u64); pub fn get(&self) -> u64; }

pub struct TypedCounter<L: LabelValue> { inner: Counter }
impl<L: LabelValue> TypedCounter<L> { pub fn new(name, help) -> Self; pub fn with(&self, l: L) -> CounterHandle; }

pub struct Gauge { /* AtomicI64 series */ }  impl Gauge { bounded, unlabelled, with -> Result<GaugeHandle>, set(i64), inc, dec, add(i64) }
pub struct GaugeHandle(Arc<AtomicI64>);      // set/inc/dec/add/get
pub struct GaugeF64 { /* AtomicU64 bits */ } // set(f64)/get()
pub struct TypedGauge<L: LabelValue>;

pub struct Buckets(Vec<f64>);                // sorted, finite, +Inf implicit
impl Buckets { pub fn latency() -> Buckets; pub fn new(bounds: &[f64]) -> Result<Buckets, MetricsError>; pub fn linear(start, width, count); pub fn exponential(start, factor, count); }
pub struct Histogram { /* buckets: Buckets, series: RwLock<BTreeMap<Vec<&'static str>, Arc<HistogramCell>>> */ }
impl Histogram { pub fn bounded(name, help, bounds, buckets) -> Self; pub fn unlabelled(name, help, buckets) -> Self; pub fn with(&self, values: &[&str]) -> Result<HistogramHandle, MetricsError>; pub fn observe(&self, v: f64); }
pub struct HistogramHandle(Arc<HistogramCell>); impl HistogramHandle { pub fn observe(&self, v: f64); pub fn observe_duration(&self, d: Duration); }
struct HistogramCell { counts: Vec<AtomicU64>, sum_bits: AtomicU64, count: AtomicU64 }
pub struct TypedHistogram<L: LabelValue>;
```

### MetricsError
```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MetricsError {
    #[error("label value {value:?} is not declared for label {label} of metric {metric}")]
    UnknownLabel { metric: &'static str, label: &'static str, value: String },   // code: unknown_label
    #[error("metric {metric} expects {expected} label values, got {got}")]
    LabelArity { metric: &'static str, expected: usize, got: usize },           // code: label_arity
    #[error("metric {name} is already registered")]
    DuplicateName { name: &'static str },                                         // code: duplicate_name
    #[error("invalid metric or label name {name:?}")]
    InvalidName { name: String },                                                  // code: invalid_name; [a-zA-Z_:][a-zA-Z0-9_:]*
    #[error("histogram buckets must be finite, strictly increasing and non-empty")]
    InvalidBuckets,                                                                // code: invalid_buckets
}
impl MetricsError { pub fn code(&self) -> &'static str; }
pub type Result<T, E = MetricsError> = core::result::Result<T, E>;
```

### axum (feature `axum`)
```rust
pub fn metrics_router<S: Clone + Send + Sync + 'static>(registry: Arc<Registry>) -> axum::Router<S>;   // GET /metrics
pub async fn metrics_handler(State(registry): State<Arc<Registry>>) -> impl IntoResponse;
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";
```

## State transitions

```
Guard lifecycle:
  init() ──INIT false→true──▶ Active{exporting}
  init() ──INIT already true──▶ Noop (warn)
  Active ──shutdown().await──▶ Flushed (Drop no-op)
  Active ──drop on MultiThread──▶ block_in_place(shutdown 5s) ──▶ Flushed
  Active ──drop on CurrentThread/no runtime──▶ warn, Unflushed (process exits)
```
