# Contract: `mbr-testkit` and `mbr-testkit-http`

Both crates are `publish = true` libraries intended as `[dev-dependencies]`; their READMEs say so. Helpers **panic** on misuse instead of returning `Result` — they are test code and a panic with a readable message is the desired failure mode. This is the documented exception to the "no unwrap outside tests" rule.

## `mbr-testkit` (no tokio, no HTTP)

```rust
pub trait Clock: Send + Sync {
    fn now(&self) -> std::time::SystemTime;
    fn instant(&self) -> std::time::Instant;
}
pub struct SystemClock;                       // real time
pub struct FakeClock;                         // Clone shares state
impl FakeClock {
    pub fn new(now: SystemTime) -> Self;
    pub fn epoch() -> Self;                   // UNIX_EPOCH
    pub fn advance(&self, d: Duration);       // moves now() and instant()
    pub fn set(&self, now: SystemTime);       // moves now() only; instant() stays monotonic
}

pub trait RandomSource: Send + Sync { fn fill_bytes(&self, dest: &mut [u8]); }
pub trait RandomSourceExt: RandomSource { fn u64(&self) -> u64; fn bytes<const N: usize>(&self) -> [u8; N]; }   // blanket
pub struct OsRandom;                          // getrandom; panics if the OS RNG fails
pub struct FakeRandom;                        // ChaCha12, deterministic
impl FakeRandom { pub fn from_seed(seed: u64) -> Self; }
```
Guarantees: `FakeRandom::from_seed(7)` yields byte-identical sequences across processes and platforms; `FakeClock::advance` never sleeps; both traits are dyn-compatible (`Arc<dyn Clock>`, `Arc<dyn RandomSource>`).

Usage pattern in a core crate:
```rust
pub struct TokenIssuer<C: Clock = SystemClock> { clock: C, .. }   // production default, FakeClock in tests
```

## `mbr-testkit-http` (axum 0.8, tower 0.5)

Re-exports everything from `mbr-testkit`.

### In-process requests
```rust
pub async fn oneshot(app: &Router, req: Request<Body>) -> Response<Bytes>;
pub async fn send<T: DeserializeOwned>(app: &Router, req: Request<Body>) -> (StatusCode, T);
pub async fn send_raw(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Bytes);
pub async fn send_json<M, B, T>(app: &Router, method: M, path: &str, body: &B) -> (StatusCode, T);   // M: TryInto<Method>, "POST" ok
pub async fn get_json<T>(app: &Router, path: &str) -> (StatusCode, T);
pub async fn get_bytes(app: &Router, path: &str) -> (StatusCode, HeaderMap, Bytes);
pub fn request<M: TryInto<Method>>(method: M, path: &str) -> http::request::Builder;
pub trait RequestBuilderExt {
    fn json<B: Serialize>(self, body: &B) -> Request<Body>;   // sets content-type: application/json
    fn empty(self) -> Request<Body>;
    fn bearer(self, token: &str) -> Self;                     // authorization: Bearer <token>
}
```
Semantics:
- `app.clone().oneshot(req)` via `tower::ServiceExt`; a service error panics with `"router returned an error: {err}"` (axum routers are infallible, so this is defensive).
- Bodies are collected with `http_body_util::Limited(16 MiB)`; exceeding it panics `"response body exceeded 16 MiB"`.
- `send`/`send_json`/`get_json` deserialise with `serde_json::from_slice`; on failure panic with `"failed to deserialise {type_name}: {err}\nstatus: {status}\nbody: {body as lossy utf8}"` (readable mismatch, US4-1).
- Headers: build the request with `request(..).header(..).json(&b)` and pass it to `send`/`oneshot`.

### Real port
```rust
pub async fn spawn(app: Router) -> ServerHandle;                                     // 127.0.0.1:0
pub async fn spawn_with(app: Router, listener: tokio::net::TcpListener) -> ServerHandle;
pub struct ServerHandle { pub addr: SocketAddr, .. }
impl ServerHandle {
    pub fn url(&self, path: &str) -> String;     // "http://127.0.0.1:{port}{path}"
    pub async fn shutdown(self);                 // graceful: oneshot → axum::serve with_graceful_shutdown → await task; resolves ≤ 1 s with idle connections
}
impl Drop for ServerHandle;                      // aborts the server task if shutdown() was not called
```
Works on current-thread and multi-thread runtimes (server is a task).

### Log capture
```rust
pub fn capture_logs() -> LogCapture;                   // installs a per-thread default subscriber; drop to uninstall
pub struct CapturedEvent { pub level: Level, pub target: String, pub message: String, pub fields: BTreeMap<String, String> }
impl LogCapture {
    pub fn events(&self) -> Vec<CapturedEvent>;
    pub fn count(&self, level: Level) -> usize;
    pub fn find(&self, level: Level, needle: &str) -> Option<CapturedEvent>;   // needle matched against message and every field value
    pub fn assert_once(&self, level: Level, needle: &str);                      // panics listing all captured events otherwise
    pub fn assert_absent(&self, needle: &str);                                  // across all levels, messages and fields
}
```
Scope: `tracing::subscriber::set_default` — current thread only. Use `#[tokio::test]` (current-thread flavour) or wrap spawned tasks in `tracing::subscriber::with_default`. Documented in the crate docs with an example.

### Example (US4 independent test)
```rust
let app = Router::new().route("/echo", post(|Json(v): Json<Value>| async move { Json(v) }));
let (status, body): (StatusCode, Value) = send_json(&app, "POST", "/echo", &json!({"a": 1})).await;
assert_eq!((status, body), (StatusCode::OK, json!({"a": 1})));

let handle = spawn(app).await;
let resp = reqwest::get(handle.url("/healthz")).await?;
handle.shutdown().await;
```
