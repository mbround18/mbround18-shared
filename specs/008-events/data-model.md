# Data Model: Events, NATS JetStream and Transactional Outbox

All types are `Send + Sync` unless stated; all public enums are `#[non_exhaustive]`; `Debug` on anything holding a credential or payload redacts it.

## Event (trait, `mbr-events-core`)
```rust
pub trait Event: Serialize + DeserializeOwned + Send + Sync + 'static {
    const SUBJECT: &'static str;      // validated at first use: no spaces, no wildcards, no trailing '.'
    const VERSION: u16 = 1;
}
```

## Envelope<T> (`mbr-events-core`)
- `id: Uuid` — v7, generated from `Clock::now()`; the `Nats-Msg-Id`.
- `subject: String` — defaults to `T::SUBJECT`; `with_subject(..)` for tenant-scoped subjects that still match the stream.
- `occurred_at: DateTime<Utc>` — from `Clock`; informational only (never used for ordering).
- `correlation_id: Option<String>`
- `schema_version: u16` — `T::VERSION`.
- `payload: T`
- Constructors: `Envelope::new(&impl Clock, payload)`, `.with_correlation_id(..)`, `.with_subject(..)`.
- Encoding: `encode(&self) -> Result<Bytes>` / `decode(&[u8]) -> Result<Self>` via `Codec::Json` (only variant); `RawEnvelope { id, subject, schema_version, correlation_id, body: Bytes }` is the untyped form used at the `dyn` boundary and in the outbox.
- Serialised shape: see `contracts/envelope.md`.

## Delivery<T> (`mbr-events-core`)
- `envelope: Envelope<T>` (or `Err(EventsError::Deserialize)` surfaced to the loop with `raw: RawEnvelope` preserved)
- `attempt: u32` — 1-based delivery count (`messaging.nats.delivery_attempt`).
- `stream_sequence: Option<u64>`, `consumer_sequence: Option<u64>`, `pending: Option<u64>`
- `headers: HeaderMap` — transport-agnostic `BTreeMap<String, Vec<String>>`.
- `ack: AckHandle` — `async fn ack()`, `nak(Option<Duration>)`, `term(reason: &str)`, `progress()`; each returns `Result<()>`; calling twice is `EventsError::Other("already acked")`.
- Memory backs `AckHandle` with a recorder; NATS backs it with `async_nats::jetstream::Message`.

## Outcome / HandlerError (`mbr-events-core`)
```rust
pub enum Outcome { Ack, Retry(Option<Duration>), Term }
pub enum HandlerError { Retry(#[source] BoxError), Permanent(#[source] BoxError) }
pub trait Handler<T: Event>: Send + Sync + 'static {
    fn handle(&self, delivery: &Envelope<T>, ctx: &HandlerContext) -> impl Future<Output = Result<Outcome, HandlerError>> + Send;
}
// blanket impl for `Fn(Envelope<T>, HandlerContext) -> impl Future<...>`
pub struct HandlerContext { pub attempt: u32, pub stream_sequence: Option<u64>, pub headers: HeaderMap, pub cancel: CancellationToken }
```

## Publisher / Subscriber / Receipt / SubscribeSpec (`mbr-events-core`)
```rust
pub trait Publisher: Send + Sync {
    fn publish<T: Event>(&self, env: Envelope<T>) -> impl Future<Output = Result<Receipt>> + Send;
    fn publish_raw(&self, raw: RawEnvelope, headers: HeaderMap) -> impl Future<Output = Result<Receipt>> + Send;
}
pub trait Subscriber: Send + Sync {
    fn subscribe<T: Event>(&self, spec: SubscribeSpec) -> impl Future<Output = Result<impl Stream<Item = Delivery<T>> + Send + Unpin>> + Send;
}
pub struct Receipt { pub id: Uuid, pub stream: Option<String>, pub sequence: Option<u64>, pub duplicate: bool }
pub struct SubscribeSpec { pub stream: String, pub durable: Option<String>, pub filter_subjects: Vec<String>, pub max_deliver: u32, pub ack_wait: Duration, pub backoff: Backoff, pub batch_size: u32, pub expires: Duration, pub replay_from_start: bool }
```
- `SubscribeSpec` is derived from `ConsumerSpec` by `ConsumerSpec::subscribe_spec()`; Memory honours `filter_subjects`, `max_deliver`, `replay_from_start` and ignores the rest.

## DynPublisher / DynBus (`mbr-events-core::dyn_bus`)
- Object-safe mirrors over `RawEnvelope`/`RawDelivery` returning `Pin<Box<dyn Future + Send>>` and `Pin<Box<dyn Stream + Send>>`; blanket `impl<P: Publisher> DynPublisher for P`, `impl<B: Publisher + Subscriber> DynBus for B`.
- `Arc<dyn DynBus>` implements `Publisher` and `Subscriber` again (typed facade) so business code never sees `Raw*`.

## Subject matching (`mbr-events-core::subject`)
- `fn matches(pattern: &str, subject: &str) -> bool` with NATS semantics: `*` one token, `>` one or more trailing tokens; `fn validate_subject`, `fn validate_filter`.
- `fn dead_letter_subject(subject) -> String` = `format!("{subject}.dead")`.

## Backoff (`mbr-events-core::backoff`)
- `Backoff(Vec<Duration>)`, `Backoff::default()` = `[1s, 5s, 30s, 2m, 10m]`, `delay(attempt: u32) -> Duration` (1-based, clamps to last), `is_empty()` rejected at construction (`Config`).

## ConsumerSpec / ConsumerLoop (`mbr-events-core::consumer`)
- `ConsumerSpec { stream: String, durable: String, filter_subjects: Vec<String>, max_deliver: u32 = 5, ack_wait: Duration = 30s, backoff: Backoff, batch_size: u32 = 32, expires: Duration = 5s, concurrency: usize = 1, dead_letter: bool = true, drain_timeout: Duration = 5s }`
  - `ConsumerSpec::builder(stream, durable)` typestate: `stream` and `durable` required at compile time; everything else defaulted; `.from_env(prefix = "NATS_CONSUMER")` overlays `NATS_CONSUMER_MAX_DELIVER`, `_ACK_WAIT`, `_BACKOFF` (comma list, humantime), `_BATCH_SIZE`, `_CONCURRENCY`, `_DEAD_LETTER`, `_DRAIN_TIMEOUT`.
- `ConsumerLoop<S, H, T>` built by `ConsumerLoop::builder().bus(S).spec(ConsumerSpec).handler(H).readiness(Option<Readiness>).finish()`; `run(self, shutdown: impl Future<Output = ()> + Send) -> Result<()>`.
- Internal `Decision { Ack, Nak(Duration), Term, DeadLetter { error: &'static str } }` from `decide(..)` (pure, unit-tested).
- Emits span `events.consume` and `tracing` fields `events_dead_lettered_total = 1`, `events_consumed_total = 1`, `events_retried_total = 1` (consumed by 004).

## StreamSpec (`mbr-events-nats::stream`)
- `StreamSpec { name: String, subjects: Vec<String>, storage: Storage = File, retention: Retention = Limits, max_age: Option<Duration>, max_bytes: Option<i64>, max_messages: Option<i64>, duplicate_window: Duration = 120s, num_replicas: usize = 1, description: Option<String>, dead_letter_for: Vec<String> }`
- `ensure_stream(js, &spec) -> Result<StreamInfo>`; `StreamSpec::covers(subject) -> bool`.
- Conflict surface: `EventsError::StreamConflict { name, field }`.

## Kv / Lease / Switches (`mbr-events-nats::kv`)
- `trait Kv` (crate-local): `create`, `get -> Option<Entry { value, revision }>`, `update(key, value, revision)`, `delete(key, revision)`, `watch_all -> Stream<Entry>`; impls `JetStreamKv`, `MemoryKv` (feature `mem`).
- `Lease { key: String, holder: Uuid, revision: u64, ttl: Duration, expires_at: DateTime<Utc> }`: `acquire(kv, key, ttl, clock) -> Result<Option<Lease>>`, `renew(&mut self) -> Result<()>`, `release(self) -> Result<()>`, `is_expired(clock) -> bool`. Stored value: `{"holder": Uuid, "expires_at": DateTime<Utc>}`.
- `Switches { snapshot: watch::Receiver<BTreeMap<String, bool>> }`: `load(kv) -> Result<Switches>`, `watch(kv) -> Result<(Switches, JoinHandle<()>)>`, `is_enabled(name) -> bool` (missing → false), `set(kv, name, bool)` (test/admin helper).

## CredentialSpec / NatsConfig (`mbr-events-nats::{credentials, config}`)
```rust
pub enum CredentialSpec { Creds(PathBuf), NKey(SecretString), Token(SecretString), UserPass(String, SecretString), None }
pub struct NatsConfig {
    pub urls: Vec<String>,                   // from NATS_URL, comma-separated; userinfo rejected
    pub credentials: CredentialSpec,
    pub name: Option<String>,                // NATS_CLIENT_NAME, default service name
    pub danger_plaintext: bool,              // NATS_DANGER_PLAINTEXT, default false
    pub tls_ca_file: Option<PathBuf>, pub tls_client_cert_file: Option<PathBuf>, pub tls_client_key_file: Option<PathBuf>,
    pub connect_timeout: Duration,           // NATS_CONNECT_TIMEOUT, default 5s
    pub request_timeout: Duration,           // NATS_REQUEST_TIMEOUT, default 10s
    pub drain_timeout: Duration,             // NATS_DRAIN_TIMEOUT, default 5s
    pub allow_inline_fallback: bool,         // NATS_ALLOW_INLINE_FALLBACK, default cfg!(debug_assertions)
    pub probe_round_trip: bool,              // NATS_PROBE_ROUND_TRIP, default false
}
```
- `NatsConfig::from_env()`, `from_lookup(&impl Lookup)`, `builder()`; `Deserialize` for figment; `Debug` redacts `credentials` to the variant name. Feature `clap`: `NatsArgs` → `into_config()`.

## ConnectionManager / ConnState (`mbr-events-nats::connection`)
- `ConnState { Connecting, Connected, Reconnecting, Closed }`; `ConnectionManager { client: ArcSwap<Client>, state: watch::Sender<ConnState>, config: NatsConfig }`.
- `connect(config) -> Result<Self>`, `client() -> Arc<Client>`, `jetstream() -> jetstream::Context`, `state() -> watch::Receiver<ConnState>`, `drain(timeout) -> Result<()>`; `impl HealthCheck` (`name = "nats"`).

## NatsBus / Bus (`mbr-events-nats::bus`)
- `NatsBus { conn: Arc<ConnectionManager>, js: jetstream::Context, clock: Arc<dyn Clock> }`: `Publisher` + `Subscriber`; `consumer_loop(spec) -> ConsumerLoopBuilder` convenience; `ensure_stream(&spec)`.
- `enum Bus { Nats(NatsBus), Memory(Memory) }` (feature `mem` enables the second variant; without it `from_env` fallback is a `Config` error): `from_env(clock)`, `into_dyn()`.

## OutboxRow / RelayConfig / RelayReport / RelayWaker (`mbr-events-outbox`)
- Table `mbr_outbox`: `id uuid pk` (= envelope id), `subject text not null`, `headers jsonb not null`, `payload bytea not null`, `created_at timestamptz not null`, `next_attempt_at timestamptz not null`, `attempts int not null default 0`, `sent_at timestamptz`, `failed_at timestamptz`, `last_error text`. State is derived: `pending` (`sent_at IS NULL AND failed_at IS NULL`), `sent`, `failed`.
- `OutboxRow` is the `sqlx::FromRow` mirror; `OutboxState { Pending, Sent, Failed }`.
- `Outbox::enqueue(conn: &mut PgConnection, env: &Envelope<T>) -> Result<Uuid>`; `enqueue_raw(conn, RawEnvelope, HeaderMap)`.
- `RelayConfig { batch_size: u32 = 100, poll_interval: Duration = 1s, backoff: Backoff, max_attempts: u32 = 10, backlog_threshold: u64 = 1000, publish_timeout: Duration = 5s }` with `from_env(prefix = "OUTBOX")`.
- `relay_once(store: &PgStore, publisher: &dyn DynPublisher, cfg: &RelayConfig, clock: &dyn Clock) -> Result<RelayReport { sent: u64, failed: u64, remaining: u64 }>`.
- `spawn_relay(store, publisher, cfg, clock, shutdown: CancellationToken) -> (JoinHandle<Result<()>>, RelayWaker)`; `RelayWaker(Arc<Notify>)::wake()`.
- `OutboxHealth { store, threshold }`: `HealthCheck` (`name = "outbox"`): `Up` when `remaining <= threshold`, `Degraded("outbox: backlog N")` above, `Down` if the count query fails.

## EventsError (`mbr-events-core::error`)
```rust
#[derive(Debug, thiserror::Error)] #[non_exhaustive]
pub enum EventsError {
    #[error("serialize: {0}")]           Serialize(#[source] serde_json::Error),
    #[error("deserialize: {0}")]         Deserialize(#[source] serde_json::Error),
    #[error("unavailable: {0}")]         Unavailable(String),
    #[error("timeout after {0:?}")]      Timeout(Duration),
    #[error("stream {name} conflict on {field}")] StreamConflict { name: String, field: &'static str },
    #[error("config: {0}")]              Config(String),
    #[error("invalid subject: {0}")]     Subject(String),
    #[error(transparent)]                Other(#[from] BoxError),
}
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;
pub type Result<T, E = EventsError> = std::result::Result<T, E>;
```
- `mbr-events-nats::error` maps `async_nats` publish/consumer/KV errors: connection/`NoResponders`/`TimedOut` → `Unavailable`/`Timeout`; `StreamNotFound` → `Config`; stream update failures → `StreamConflict`; everything else → `Other`.
- `mbr-events-outbox` returns `StoreError` (007) from SQL paths and `EventsError` from publish paths; `From<StoreError> for EventsError` maps `Unavailable` → `Unavailable`, else `Other`.
