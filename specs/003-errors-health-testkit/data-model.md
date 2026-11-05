# Data Model: API Errors, Health Probes and HTTP Test Kit

## Crate `mbr-errors`

### `ApiError`
```rust
pub struct ApiError {
    status: http::StatusCode,                        // 4xx/5xx; 2xx/3xx → debug_assert + clamp 500
    code: Cow<'static, str>,                         // stable machine-readable, snake_case
    message: Cow<'static, str>,                      // user-safe
    request_id: Option<String>,
    cause: Option<Box<dyn std::error::Error + Send + Sync>>,   // never serialised
    cause_kind: Option<&'static str>,                // type_name of the cause, for error.kind
    format: Option<ErrorFormat>,                     // per-error override
}
impl ApiError {
    pub fn new(status: StatusCode, code: impl Into<Cow<'static, str>>, message: impl Into<Cow<'static, str>>) -> Self;
    pub fn bad_request(code, message) -> Self;        // 400
    pub fn unauthorized(code, message) -> Self;       // 401
    pub fn forbidden(code, message) -> Self;          // 403
    pub fn not_found(code, message) -> Self;          // 404
    pub fn conflict(code, message) -> Self;           // 409
    pub fn unprocessable(code, message) -> Self;      // 422
    pub fn too_many_requests(code, message) -> Self;  // 429
    pub fn internal<E: std::error::Error + Send + Sync + 'static>(cause: E) -> Self;  // 500 "internal" "internal server error"
    pub fn with_request_id(self, id: impl Into<String>) -> Self;
    pub fn with_cause<E>(self, cause: E) -> Self;    // attach a cause to a non-internal error (logged at warn, hidden)
    pub fn format(self, f: ErrorFormat) -> Self;
    pub fn status(&self) -> StatusCode; pub fn code(&self) -> &str; pub fn message(&self) -> &str; pub fn request_id(&self) -> Option<&str>;
    pub fn render(self) -> Rendered;                  // core: logs once, builds body (see contracts/api-error-json.md)
}
impl Display for ApiError;   // "{status} {code}: {message}" — never the cause
impl Debug for ApiError;     // includes cause (Debug is for logs, not bodies)
impl std::error::Error for ApiError;  // source() = cause

pub struct Rendered { pub status: StatusCode, pub content_type: &'static str, pub body: String, pub request_id: Option<String> }
```

### Codes table (stable strings)
| Code | Status | Producer |
|---|---|---|
| `bad_request` | 400 | `bad_request` default when caller passes it; `From<serde_json::Error>` uses `invalid_json` |
| `invalid_json` | 400 | `From<serde_json::Error>`, `From<JsonRejection>` (syntax/data) |
| `invalid_path` | 400 | `From<PathRejection>` |
| `invalid_query` | 400 | `From<QueryRejection>` |
| `unauthorized` | 401 | caller |
| `forbidden` | 403 | caller |
| `not_found` | 404 | caller; `From<sqlx::Error::RowNotFound>` |
| `conflict` | 409 | caller |
| `unsupported_media_type` | 415 | `From<JsonRejection::MissingJsonContentType>` |
| `unprocessable` | 422 | caller |
| `too_many_requests` | 429 | caller |
| `internal` | 500 | `internal(cause)`; every unmatched `From` |
| `upstream_unavailable` | 502 | `From<reqwest::Error>` when `is_connect()` |
| `upstream_timeout` | 504 | `From<reqwest::Error>` when `is_timeout()` |

Callers may use any other snake_case code with the constructors; the table lists the ones the crate emits itself.

### `ErrorFormat`, `ProblemTypes`
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)] pub enum ErrorFormat { #[default] Simple, Problem }
pub fn set_default_format(f: ErrorFormat) -> Result<(), ErrorFormat>;   // Err(current) if already set
pub fn default_format() -> ErrorFormat;

#[derive(Clone, Debug, Default)] pub struct ProblemTypes(BTreeMap<&'static str, Cow<'static, str>>);
impl ProblemTypes { pub fn new() -> Self; pub fn with(self, code: &'static str, uri: impl Into<Cow<'static, str>>) -> Self; pub fn get(&self, code: &str) -> &str /* "about:blank" default */; }
pub fn set_problem_types(t: ProblemTypes) -> Result<(), ProblemTypes>;
```

### `RequestId`
```rust
#[derive(Clone, Debug, PartialEq, Eq)] pub struct RequestId(pub String);
pub mod request_id {
    pub async fn scope<F: Future>(id: RequestId, fut: F) -> F::Output;   // tokio task_local
    pub fn current() -> Option<RequestId>;
}
```

### Feature `axum`
`impl IntoResponse for ApiError` (uses `render()`, inserts `RequestId` into response extensions when known); `impl From<axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection}> for ApiError`.

### Feature `graphql`
```rust
impl async_graphql::ErrorExtensions for ApiError;   // extensions: code, status (number), requestId?
pub mod graphql { pub fn classify(resp: async_graphql::Response) -> async_graphql::Response; }
```

## Crate `mbr-health`

### `Status`, `HealthCheck`, `DynHealthCheck`
```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status { Up, Degraded(Cow<'static, str>), Down(Cow<'static, str>) }
impl Status { pub fn degraded(r: impl Into<Cow<'static,str>>) -> Self; pub fn down(r) -> Self; pub fn is_up(&self) -> bool; pub fn reason(&self) -> Option<&str>; pub fn as_str(&self) -> &'static str /* "up"|"degraded"|"down" */; }

pub trait HealthCheck: Send + Sync {
    fn name(&self) -> &str;
    fn check(&self) -> impl Future<Output = Status> + Send;
}
pub trait DynHealthCheck: Send + Sync {
    fn name(&self) -> &str;
    fn check_dyn(&self) -> Pin<Box<dyn Future<Output = Status> + Send + '_>>;
}
impl<T: HealthCheck> DynHealthCheck for T;
impl HealthCheck for Arc<dyn DynHealthCheck>;   // so Arc<dyn ..> can be registered too

#[derive(Clone, Debug)] pub struct StaticCheck { name: Cow<'static, str>, status: Status }   // StaticCheck::new("name", Status::Up); StaticCheck::up("name")
```

### `HealthChecks` registry
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Kind { Hard, Soft }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)] pub enum HealthFormat { #[default] Text, Json }

pub struct HealthChecksBuilder { .. }
impl HealthChecks {
    pub fn new() -> HealthChecksBuilder;
}
impl HealthChecksBuilder {
    pub fn hard(self, name: impl Into<Cow<'static, str>>, check: impl HealthCheck + 'static) -> Self;  // panics on duplicate name
    pub fn soft(self, name, check) -> Self;                                                            // panics on duplicate name
    pub fn timeout(self, d: Duration) -> Self;          // default 5s, per check
    pub fn format(self, f: HealthFormat) -> Self;       // default Text
    pub fn now_fn(self, f: fn() -> SystemTime) -> Self; // default SystemTime::now
    pub fn finish(self) -> HealthChecks;
}
#[derive(Clone)] pub struct HealthChecks(Arc<Inner>);   // Inner { entries: Vec<Entry{name, kind, check: Arc<dyn DynHealthCheck>}>, timeout, format, now }
impl HealthChecks {
    pub async fn run(&self) -> Report;                  // concurrent, timeout + panic isolation, spans
    pub fn format(&self) -> HealthFormat;
    pub fn is_empty(&self) -> bool;
}
```

### `Report`
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Overall { Up, Degraded, Down }   // as_str: "up"|"degraded"|"down"
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult { pub name: Cow<'static, str>, pub kind: Kind, pub status: Status, pub duration: Duration }
#[derive(Clone, Debug)]
pub struct Report { pub overall: Overall, pub checks: Vec<CheckResult>, pub timestamp: SystemTime }
impl Report {
    pub fn status_code(&self) -> u16;                   // 200 | 503
    pub fn text(&self) -> String;                       // "ok" | "{name}: {reason}"
    pub fn json(&self) -> serde_json::Value;            // contracts/health-endpoints.md
    pub fn first_hard_failure(&self) -> Option<&CheckResult>;
}
```

### `Readiness`
```rust
#[derive(Clone)] pub struct Readiness(Arc<ReadinessInner>);  // flags: Vec<(&'static str, AtomicBool)>, last_cycle: Mutex<Option<Instant>>, max_cycle_age: Option<Duration>
impl Readiness {
    pub fn flags(names: &[&'static str]) -> Self;        // all false
    pub fn max_cycle_age(self, d: Duration) -> Self;
    pub fn set(&self, name: &str, value: bool);          // panics on unknown flag (configuration error)
    pub fn get(&self, name: &str) -> bool;
    pub fn last_cycle(&self, at: Instant);
    pub fn is_ready(&self) -> bool;                      // all flags true && cycle fresh
    pub fn unmet(&self) -> Option<Cow<'static, str>>;    // first unmet flag name | "last cycle too old"
}
impl HealthCheck for Readiness { fn name(&self) -> &str { "readiness" } /* Up | Down("not {flag}") */ }
pub struct ReadinessCheck { name: Cow<'static, str>, inner: Readiness }  // ReadinessCheck::new("sync", readiness) — same behaviour, custom name
```
Reason strings: unmet flag `synced` → `not synced`; stale cycle → `last cycle older than {max_cycle_age}`.

### `testkit`
```rust
pub mod testkit {
    pub async fn assert_check_contract<C: HealthCheck>(check: &C);   // name non-empty & stable; check() resolves within 5s; two consecutive calls both return a Status; Status is Clone+Debug
}
```

### Feature `axum`
```rust
pub fn health_router<S: Clone + Send + Sync + 'static>(checks: HealthChecks) -> axum::Router<S>;
```

## Crate `mbr-testkit`

```rust
pub trait Clock: Send + Sync { fn now(&self) -> SystemTime; fn instant(&self) -> Instant; }
#[derive(Clone, Copy, Debug, Default)] pub struct SystemClock;
#[derive(Clone, Debug)] pub struct FakeClock(Arc<Mutex<FakeState>>);
impl FakeClock { pub fn new(now: SystemTime) -> Self; pub fn epoch() -> Self /* UNIX_EPOCH */; pub fn advance(&self, d: Duration); pub fn set(&self, now: SystemTime); }
impl Clock for FakeClock; impl Clock for SystemClock; impl<C: Clock + ?Sized> Clock for Arc<C> / &C / Box<C>;

pub trait RandomSource: Send + Sync { fn fill_bytes(&self, dest: &mut [u8]); }
impl dyn RandomSource { /* provided helpers as extension trait: */ }
pub trait RandomSourceExt: RandomSource { fn u64(&self) -> u64; fn bytes<const N: usize>(&self) -> [u8; N]; }  // blanket impl
#[derive(Clone, Copy, Debug, Default)] pub struct OsRandom;
#[derive(Debug)] pub struct FakeRandom(Mutex<rand_chacha::ChaCha12Rng>);
impl FakeRandom { pub fn from_seed(seed: u64) -> Self; }
```

## Crate `mbr-testkit-http`

```rust
pub use mbr_testkit::*;

pub async fn oneshot(app: &Router, req: Request<Body>) -> Response<Bytes>;               // body collected (16 MiB cap)
pub async fn send<T: DeserializeOwned>(app: &Router, req: Request<Body>) -> (StatusCode, T);
pub async fn send_raw(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Bytes);
pub async fn send_json<M, B: Serialize, T: DeserializeOwned>(app: &Router, method: M, path: &str, body: &B) -> (StatusCode, T) where M: TryInto<Method>, M::Error: Debug;
pub async fn get_json<T: DeserializeOwned>(app: &Router, path: &str) -> (StatusCode, T);
pub async fn get_bytes(app: &Router, path: &str) -> (StatusCode, HeaderMap, Bytes);
pub fn request<M>(method: M, path: &str) -> http::request::Builder;
pub trait RequestBuilderExt { fn json<B: Serialize>(self, body: &B) -> Request<Body>; fn empty(self) -> Request<Body>; fn bearer(self, token: &str) -> Self; }
impl RequestBuilderExt for http::request::Builder;

pub async fn spawn(app: Router) -> ServerHandle;
pub async fn spawn_with(app: Router, listener: tokio::net::TcpListener) -> ServerHandle;
pub struct ServerHandle { pub addr: SocketAddr, .. }
impl ServerHandle { pub fn url(&self, path: &str) -> String; pub async fn shutdown(self); }
impl Drop for ServerHandle;   // aborts the task if still running

pub fn capture_logs() -> LogCapture;
pub struct LogCapture { .. }   // holds tracing DefaultGuard
#[derive(Clone, Debug)] pub struct CapturedEvent { pub level: tracing::Level, pub target: String, pub message: String, pub fields: BTreeMap<String, String> }
impl LogCapture { pub fn events(&self) -> Vec<CapturedEvent>; pub fn count(&self, level: Level) -> usize; pub fn find(&self, level: Level, needle: &str) -> Option<CapturedEvent>; pub fn assert_once(&self, level: Level, needle: &str); pub fn assert_absent(&self, needle: &str); }
```

## Relationships

```
mbr-errors ─[axum]─> IntoResponse ──> mbr-server (005), mbr-auth-axum (006), mbr-graphql-axum (010)
           ─[graphql]─> ErrorExtensions/classify ──> 010
RequestId  <── inserted by 005 request-id layer; read by ApiError::render via task-local

mbr-health core: HealthCheck <─impl── StaticCheck, Readiness, ReadinessCheck, adapters 006–008
                 HealthChecks ──run()──> Report ──[axum]──> health_router ──> 005 mounts; fluxified probes hit it
                 testkit::assert_check_contract ──> every adapter's tests

mbr-testkit (Clock, RandomSource) <── dev-dep of every crate; mbr-testkit-http re-exports it
mbr-testkit-http ──> oneshot/send_json/spawn/capture_logs ──> tests in 003+ (SC-004)
```

## Exit codes / status codes

No process exit codes in this feature. HTTP: `/healthz` always 200; `/readyz` 200 (`up`/`degraded`) or 503 (`down`); `ApiError` statuses per codes table.
