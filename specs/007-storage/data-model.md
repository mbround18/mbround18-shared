# Data Model: Storage, Blobs, Sealing and Cache

Type signatures are the design intent; field names are binding, exact generic bounds may be adjusted during implementation as long as the contracts hold. All traits are RPITIT with `Send` futures; `Dyn*` wrappers box futures only at the `Arc<dyn>` boundary. All error enums are `#[non_exhaustive]` `thiserror` enums with a crate `Result<T>` alias.

## mbr-store-core

### StoreError

```rust
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("conflict{}", constraint.as_deref().map(|c| format!(" on {c}")).unwrap_or_default())]
    Conflict { constraint: Option<String> },           // code "conflict",        409
    #[error("not found")]
    NotFound,                                          // code "not_found",       404
    #[error("store unavailable: {0}")]
    Unavailable(Cow<'static, str>),                    // code "unavailable",     503, retryable
    #[error("invalid cursor")]
    InvalidCursor,                                     // code "invalid_cursor",  400
    #[error("migration drift at version {version}")]
    MigrationDrift { version: i64 },                   // code "internal",        500
    #[error("store configuration: {0}")]
    Config(String),                                    // code "internal",        500 (never contains a URL)
    #[error(transparent)]
    Other(#[from] BoxError),                           // code "internal",        500
}
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;
pub type Result<T> = std::result::Result<T, StoreError>;

impl StoreError {
    pub fn code(&self) -> &'static str;                // table above
    pub fn is_retryable(&self) -> bool;                // true only for Unavailable
    pub fn other(e: impl Into<BoxError>) -> Self;
}
impl From<StoreError> for mbr_errors::ApiError;        // per error-classification.md
```

### Paging

```rust
pub trait Keyset: Serialize + DeserializeOwned + Send + Sync + 'static {}
impl<T: Serialize + DeserializeOwned + Send + Sync + 'static> Keyset for T {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cursor(String);                               // base64url(0x01 || json(keyset)), opaque to clients
impl Cursor {
    pub fn encode<K: Keyset>(k: &K) -> Cursor;
    pub fn decode<K: Keyset>(&self) -> Result<K>;        // InvalidCursor on any failure
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug)]
pub struct Limit { pub value: u32 }                       // Limit::clamp(requested: Option<u32>, default: u32, max: u32)

#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<Cursor>,
}
impl<T> Page<T> {
    /// `rows` were fetched with `limit + 1`; keeps `limit`, derives `next_cursor` from the last kept row.
    pub fn from_rows<K: Keyset>(rows: Vec<T>, limit: Limit, keyset_of: impl Fn(&T) -> K) -> Page<T>;
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U>;
}
```

### JobQueue port

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct JobId(pub Uuid);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job<P> { pub id: JobId, pub kind: String, pub payload: P, pub attempts: u32, pub available_at: DateTime<Utc> }

#[derive(Clone, Copy, Debug)]
pub struct Backoff { pub base: Duration, pub max: Duration, pub factor: f32 }   // Backoff::delay(attempts) -> Duration
impl Default for Backoff;                                                          // 1 s, 10 min, 2.0

pub trait JobQueue: Send + Sync {
    type Payload: Serialize + DeserializeOwned + Send;
    fn enqueue(&self, kind: &str, payload: Self::Payload, run_at: Option<DateTime<Utc>>) -> impl Future<Output = Result<JobId>> + Send;
    fn claim(&self, kinds: &[&str], lease: Duration) -> impl Future<Output = Result<Option<Job<Self::Payload>>>> + Send;
    fn complete(&self, id: JobId) -> impl Future<Output = Result<()>> + Send;
    fn fail(&self, id: JobId, backoff: Backoff, reason: &str) -> impl Future<Output = Result<()>> + Send;
}
pub struct MemoryJobQueue<P, C: Clock> { .. }   // feature mem; claim honours lease expiry via the injected Clock
```

Memory and Postgres implement the same leasing rule: a claimed job is invisible until `lease` elapses or `complete`/`fail` is called; `fail` increments `attempts` and sets `available_at = now + backoff.delay(attempts)`.

### KvStore port

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvEntry<V> { pub key: String, pub value: V, pub expires_at: Option<DateTime<Utc>> }

pub trait KvStore: Send + Sync {
    type Value: Serialize + DeserializeOwned + Send + Sync;
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<KvEntry<Self::Value>>>> + Send;
    fn put(&self, key: &str, value: Self::Value, ttl: Option<Duration>) -> impl Future<Output = Result<()>> + Send;
    fn delete(&self, key: &str) -> impl Future<Output = Result<bool>> + Send;
    fn list_prefix(&self, prefix: &str, limit: Limit, cursor: Option<Cursor>) -> impl Future<Output = Result<Page<KvEntry<Self::Value>>>> + Send;
}
pub struct MemoryKv<V, C: Clock> { .. }         // feature mem
```

`KvStore` is the minimal document port the spec's `kv_suite` exercises; `MongoKv` implements it over one collection. It is deliberately not a generic repository.

## mbr-store-postgres

```rust
pub struct PgStoreBuilder { cfg: DatabaseConfig, danger_plaintext: bool, ready_timeout: Duration /*2 s*/, max_limit: u32 /*1000*/, migrator: Option<&'static Migrator> }
impl PgStore {
    pub fn builder(cfg: DatabaseConfig) -> PgStoreBuilder;
    pub async fn connect(cfg: DatabaseConfig) -> Result<PgStore>;          // = builder(cfg).connect()
    pub fn pool(&self) -> &PgPool;
    pub async fn begin(&self) -> Result<Transaction<'static, Postgres>>;   // classify applied
    pub async fn migrate(&self) -> Result<()>;                              // owner connection, MigrationDrift on checksum mismatch
    pub async fn migrate_with(&self, m: &Migrator) -> Result<()>;
    #[cfg(any(test, feature = "testkit"))]
    pub async fn migrate_to(&self, version: i64) -> Result<()>;
    pub fn limits(&self) -> (u32 /*default*/, u32 /*max*/);
}
impl PgStoreBuilder {
    pub fn danger_plaintext(self, yes: bool) -> Self;
    pub fn ready_timeout(self, d: Duration) -> Self;
    pub fn migrator(self, m: &'static Migrator) -> Self;
    pub async fn connect(self) -> Result<PgStore>;
}
impl HealthCheck for PgStore { name = "postgres"; check = SELECT 1 within ready_timeout -> Up | Down("postgres: <kind>") }
impl Debug for PgStore { "PgStore { host, database, app_role, max_connections }" } // no URL, no password

pub fn classify(e: sqlx::Error) -> StoreError;
pub trait ResultExt<T> { fn classify(self) -> Result<T>; }  // for sqlx::Result<T>

pub mod lock { pub async fn advisory_xact_lock(conn: &mut PgConnection, key: i64) -> Result<()>; pub fn key_for(namespace: &str, id: &str) -> i64 /* first 8 bytes of sha256 */ }

pub mod jobs {
    pub struct PgJobQueue<P> { pool: PgPool, table: String /* default "mbr_jobs" */ }
    pub const JOBS_MIGRATION: &str = include_str!("../migrations/0001_mbr_jobs.sql");
    impl<P> JobQueue for PgJobQueue<P> { .. }          // claim = UPDATE ... WHERE id = (SELECT id ... FOR UPDATE SKIP LOCKED LIMIT 1) RETURNING *
}

pub mod paging { pub async fn fetch_page<T, K>(exec, base_sql: &str, order: &[&str], cursor: Option<Cursor>, limit: Limit, keyset_of) -> Result<Page<T>>; }

#[macro_export] macro_rules! migrations_build_script  { () => { println!("cargo:rerun-if-changed=migrations"); } }
#[macro_export] macro_rules! migrate { () => { $crate::sqlx::migrate!("./migrations") }; ($path:literal) => { $crate::sqlx::migrate!($path) } }

#[cfg(feature = "sqlite")]
pub struct SqliteStore { pool: SqlitePool }           // connect(path) WAL + foreign_keys=on; in_memory() max_connections=1; migrate(); HealthCheck name "sqlite"

#[cfg(feature = "testkit")]
pub struct SchemaHarness { schema: String, pool: PgPool }   // new(store) creates schema mbr_test_<rand>, pool with after_connect SET search_path; Drop schedules DROP SCHEMA CASCADE
```

`migrations/0001_mbr_jobs.sql` (table `mbr_jobs`): `id uuid pk`, `kind text`, `payload jsonb`, `attempts int`, `available_at timestamptz`, `leased_until timestamptz null`, `completed_at timestamptz null`, `last_error text null`, index on `(kind, available_at) where completed_at is null`.

## mbr-store-mongo

```rust
pub struct MongoConfig { pub uri: SecretString, pub server_selection_timeout: Duration /*5 s*/, pub danger_plaintext: bool }
#[cfg(feature = "clap")] #[derive(clap::Args)] pub struct MongoArgs { mongodb_uri: Option<String> /*MONGODB_URI, hide_env_values*/, mongodb_uri_file: Option<PathBuf> /*MONGODB_URI_FILE*/ } // into_config()

pub struct MongoStores { client: Client, db: Database }
impl MongoStores {
    pub async fn connect(cfg: MongoConfig) -> Result<MongoStores>;         // Config("database missing from URI") if no db path; pings once
    pub fn database(&self) -> &Database;
    pub fn collection<T>(&self, name: &str) -> Collection<T>;
    pub async fn ensure_indexes(&self, specs: &[IndexSpec]) -> Result<()>;
}
pub struct IndexSpec { pub collection: &'static str, pub name: &'static str, pub keys: Document, pub unique: bool, pub expire_after: Option<Duration>, pub partial_filter: Option<Document> }
impl HealthCheck for MongoStores { name = "mongodb"; check = db.run_command(ping) within 2 s }
pub fn classify(e: mongodb::error::Error) -> StoreError;

pub struct MongoKv<V> { coll: Collection<KvDoc<V>> }  // KvStore impl; docs { _id: String, value: V, expires_at: Option<DateTime> }; ensure_indexes adds TTL index expire_after 0 on expires_at
```

## mbr-blob-core

```rust
pub struct BlobKey(String);                             // BlobKey::new(s) -> Result<BlobKey>: non-empty, no NUL, no "..", no leading "/", no "//", <= 1024 bytes
pub enum Body { Bytes(Bytes), Stream { stream: BoxStream<'static, io::Result<Bytes>>, size_hint: Option<u64> } }
#[derive(Default)] pub struct PutOptions { pub content_type: Option<String>, pub cache_control: Option<String>, pub if_none_match: bool /* create-only */ }
pub struct BlobMeta { pub key: BlobKey, pub size: u64, pub etag: Option<String>, pub content_type: Option<String>, pub last_modified: Option<DateTime<Utc>> }
pub struct Blob { pub meta: BlobMeta, pub body: Body }
pub struct ListPage { pub items: Vec<BlobMeta>, pub common_prefixes: Vec<String>, pub continuation: Option<String> }

pub trait BlobStore: Send + Sync {
    fn put(&self, key: &BlobKey, body: Body, opts: PutOptions) -> impl Future<Output = Result<BlobMeta>> + Send;
    fn get(&self, key: &BlobKey) -> impl Future<Output = Result<Option<Blob>>> + Send;
    fn get_range(&self, key: &BlobKey, range: Range<u64>) -> impl Future<Output = Result<Option<Blob>>> + Send;
    fn head(&self, key: &BlobKey) -> impl Future<Output = Result<Option<BlobMeta>>> + Send;
    fn delete(&self, key: &BlobKey) -> impl Future<Output = Result<()>> + Send;           // idempotent
    fn list(&self, prefix: &str, continuation: Option<&str>, limit: usize) -> impl Future<Output = Result<ListPage>> + Send;
    fn copy(&self, from: &BlobKey, to: &BlobKey) -> impl Future<Output = Result<BlobMeta>> + Send;
    fn delete_prefix(&self, prefix: &str) -> impl Future<Output = Result<u64>> + Send;
}
pub trait Presign: Send + Sync {
    fn presign_get(&self, key: &BlobKey, ttl: Duration) -> impl Future<Output = Result<Url>> + Send;
    fn presign_put(&self, key: &BlobKey, ttl: Duration, opts: &PutOptions) -> impl Future<Output = Result<Url>> + Send;
    fn upload_ticket(&self, key: &BlobKey, ttl: Duration, constraints: UploadConstraints) -> impl Future<Output = Result<UploadTicket>> + Send;
}
pub struct UploadConstraints { pub max_size: Option<u64>, pub content_type: Option<String> }
pub struct UploadTicket { pub url: Url, pub method: &'static str /* "PUT" */, pub headers: Vec<(String, String)>, pub expires_at: DateTime<Utc>, pub constraints: UploadConstraints }

#[non_exhaustive] pub enum BlobError { NotFound, AlreadyExists, InvalidKey(String), TooLarge { limit: u64 }, Unavailable(Cow<'static, str>), Unsupported(&'static str), Config(String), Other(#[from] BoxError) }
impl BlobError { pub fn is_retryable(&self) -> bool /* Unavailable */ }
impl From<BlobError> for ApiError;                     // feature errors: 404 not_found, 409 already_exists, 400 invalid_key, 413 too_large, 503 unavailable, 500 internal

pub struct DynBlobStore(Arc<dyn BlobStoreDyn>);        // boxed-future object-safe twin with blanket impl
pub struct Prefixed<S: BlobStore> { inner: S, prefix: String }   // rewrites keys on the way in and out
pub struct MemoryBlobStore { .. }                      // feature mem; also implements Presign returning memory:// URLs so Presign code paths are testable
```

## mbr-blob-s3

```rust
pub struct S3Config { pub endpoint: Url, pub public_endpoint: Option<Url>, pub bucket: BucketPrefix, pub region: String, pub access_key_id: String, pub secret_access_key: SecretString, pub path_style: bool /*true when endpoint set*/, pub allow_http: bool }
impl S3Config { pub fn from_env() -> Result<Self>; pub fn from_lookup(l: &impl Lookup) -> Result<Self>; }   // S3_ENDPOINT, S3_PUBLIC_ENDPOINT, S3_BUCKET, S3_REGION (default us-east-1), S3_ACCESS_KEY_ID, S3_SECRET_ACCESS_KEY[_FILE|_BASE64], S3_ALLOW_HTTP
pub struct BucketPrefix { bucket: String, prefix: Option<String> }   // parse("bucket/prefix"), bucket 3..=63 chars, [a-z0-9.-], no leading/trailing '-' or '.', no ".."
pub struct S3BlobStore { store: Arc<AmazonS3>, signer: Option<Arc<AmazonS3>>, cfg: S3Config }
impl S3BlobStore { pub async fn connect(cfg: S3Config) -> Result<Self>; pub async fn ensure_bucket(&self, create: bool) -> Result<()>; #[cfg(feature = "bucket-admin")] pub async fn apply_cors(&self, rules: &[CorsRule]) -> Result<()>; }
pub struct CorsRule { pub allowed_origins: Vec<String>, pub allowed_methods: Vec<String>, pub allowed_headers: Vec<String>, pub expose_headers: Vec<String>, pub max_age: Option<Duration> }
impl BlobStore for S3BlobStore; impl Presign for S3BlobStore; impl HealthCheck for S3BlobStore { name = "s3"; check = list(prefix, limit 1) within 2 s }
```

## mbr-blob-fs

```rust
pub struct FsBlobStore { root: PathBuf, write_once: bool, dir_mode: u32 /*0o700*/, file_mode: u32 /*0o600*/ }
impl FsBlobStore { pub fn builder(root: impl Into<PathBuf>) -> FsBlobStoreBuilder; pub async fn open(root) -> Result<Self>; }
impl FsBlobStoreBuilder { write_once(bool), dir_mode(u32), file_mode(u32), open() }
impl BlobStore for FsBlobStore; impl HealthCheck for FsBlobStore { name = "blob_fs"; check = root is a writable directory }
#[cfg(feature = "digest")] pub mod digest { pub async fn sha256_file(path) -> io::Result<[u8; 32]>; pub async fn blake3_file(path) -> io::Result<[u8; 32]>; pub fn content_key(prefix: &str, digest: &[u8]) -> BlobKey /* prefix/ab/cd/abcd... */ }
```

## mbr-seal

```rust
pub struct RecordBinding<'a> { pub table: &'a str, pub id: &'a str, pub tenant: Option<&'a str>, pub schema_version: u32 }
impl RecordBinding<'_> { pub fn canonical(&self) -> Vec<u8>; }

pub struct MasterKey(Zeroizing<[u8; 32]>);              // Debug = "MasterKey([REDACTED])"
impl MasterKey { pub fn from_bytes([u8;32]); pub fn from_file(path, allow_permissive_mode: bool) -> Result<Self>; pub fn from_env(name: &str) -> Result<Self>; pub fn from_lookup(l, name) -> Result<Self>; }
pub struct KeyRing { keys: BTreeMap<u16, MasterKey>, primary: u16 }
impl KeyRing { pub fn new(version: u16, key: MasterKey) -> Self; pub fn with_retired(self, version: u16, key: MasterKey) -> Result<Self>; pub fn from_env() -> Result<Self>; pub fn primary_version(&self) -> u16; }

pub trait RandomSource: Send + Sync { fn fill_bytes(&self, buf: &mut [u8]); }
pub struct OsRandom;

pub struct Sealer { ring: KeyRing, rng: Arc<dyn RandomSource>, unbound: bool }
impl Sealer {
    pub fn builder(ring: KeyRing) -> SealerBuilder;
    pub fn seal(&self, binding: &RecordBinding<'_>, plaintext: &[u8]) -> Result<Vec<u8>>;
    pub fn open(&self, binding: &RecordBinding<'_>, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>>;
    pub fn rewrap(&self, binding: &RecordBinding<'_>, blob: &[u8]) -> Result<Vec<u8>>;      // to primary; no-op clone if already primary
    pub fn key_version(blob: &[u8]) -> Result<u16>;
}
impl SealerBuilder { random(Arc<dyn RandomSource>); #[cfg(feature = "unbound-aad")] unbound_aad(); build() -> Sealer }

#[non_exhaustive] pub enum SealError { Tampered, UnknownKeyVersion(u16), Malformed(&'static str), InsecureKeyFile { path: PathBuf, mode: u32 }, InvalidKeyMaterial, Io { path: PathBuf, #[source] source: io::Error }, Config(String) }

#[cfg(feature = "legacy")] pub mod legacy { pub fn open_finops_v1(key: &MasterKey, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>>; pub fn open_fathom_ks1(key: &MasterKey, aad: &[u8], blob: &[u8]) -> Result<Zeroizing<Vec<u8>>>; }
#[cfg(feature = "unbound-aad")] pub struct Legacy; impl Legacy { pub fn viki_v1(key: &MasterKey, s: &str) -> Result<Zeroizing<Vec<u8>>>; }
```

## mbr-cache-redis

```rust
pub struct KeyNamespace { service: String }  // new(service) -> Result<Self>; key(area, id) -> String
pub struct LockGuard { key: String, token: String, released: bool, .. }   // async release(self) -> Result<bool>; Drop spawns best-effort release
pub trait Cache: Send + Sync {
    fn get<T: DeserializeOwned + Send>(&self, area: &str, id: &str) -> impl Future<Output = Result<Option<T>>> + Send;
    fn set<T: Serialize + Sync>(&self, area: &str, id: &str, value: &T, ttl: Duration) -> impl Future<Output = Result<()>> + Send;
    fn delete(&self, area: &str, id: &str) -> impl Future<Output = Result<bool>> + Send;
    fn get_or_compute<T, F, Fut>(&self, area: &str, id: &str, ttl: Duration, f: F) -> impl Future<Output = Result<T>> + Send
        where T: Serialize + DeserializeOwned + Send + Sync, F: FnOnce() -> Fut + Send, Fut: Future<Output = Result<T>> + Send;
    fn try_lock(&self, id: &str, ttl: Duration) -> impl Future<Output = Result<Option<LockGuard>>> + Send;
    fn queue_push<T: Serialize + Sync>(&self, queue: &str, item: &T) -> impl Future<Output = Result<()>> + Send;
    fn queue_pop<T: DeserializeOwned + Send>(&self, queue: &str, timeout: Duration) -> impl Future<Output = Result<Option<T>>> + Send;
}
#[non_exhaustive] pub enum CacheError { Unavailable(Cow<'static, str>), Serde(#[source] serde_json::Error), InvalidKey(String), Config(String), Other(#[from] BoxError) }

pub struct MemoryCache<C: Clock> { ns: KeyNamespace, clock: C, .. }     // feature mem; TTL evaluated against clock.now()
pub struct RedisConfig { pub url: SecretString /*REDIS_URL[_FILE]*/, pub danger_plaintext: bool, pub degrade_on_error: bool, pub response_timeout: Duration /*2 s*/ }
pub struct RedisCache { ns: KeyNamespace, mgr: ConnectionManager, cfg: RedisConfig }   // feature redis; Clone
impl RedisCache { pub fn builder(service: &str) -> RedisCacheBuilder; }
impl RedisCacheBuilder { pub fn degrade_on_error(bool); pub fn danger_plaintext(bool); pub async fn connect(self, cfg: RedisConfig) -> Result<RedisCache>; pub async fn connect_env(self) -> Result<RedisCache>; }
impl Cache for RedisCache; impl HealthCheck for RedisCache { name = "redis"; PING within 1 s -> Up | Degraded("redis: unreachable") }
```

## mbr-store-testkit

```rust
#[macro_export] macro_rules! blob_store_conformance { ($factory:expr $(, ignore = $ig:literal)?) => { /* mod with one #[tokio::test] per case */ } }
#[macro_export] macro_rules! cache_conformance     { ($factory:expr /* (cache, FakeClock) */ $(, ignore)?) => { .. } }
#[macro_export] macro_rules! kv_conformance        { ($factory:expr $(, ignore)?) => { .. } }
#[macro_export] macro_rules! job_queue_conformance { ($factory:expr $(, ignore)?) => { .. } }
pub async fn blob_store_suite<S: BlobStore>(make: impl Fn() -> Fut) ; // and cache_suite, kv_suite, job_queue_suite
#[cfg(feature = "integration")] pub mod containers {
    pub struct Postgres { pub url: SecretString, pub owner_url: SecretString, pub app_role: String, _c: ContainerAsync<..> }
    pub async fn postgres() -> Result<Arc<Postgres>, ContainerError>;   // creates role app_role and grants on public; shared while any Arc lives
    pub async fn mongo() -> Mongo { uri };
    pub async fn redis() -> Redis { url };
    pub async fn minio() -> Result<Arc<Minio>, ContainerError> { endpoint, access_key, secret_key, bucket }; // rustfs/rustfs image
}
```

## Relationships

- `PgStore`, `SqliteStore`, `MongoStores`, `S3BlobStore`, `FsBlobStore`, `RedisCache` each implement `mbr_health::HealthCheck` and register with `HealthChecks::hard` (stores, blobs) or `::soft` (Redis).
- `StoreError`, `BlobError`, `CacheError` convert into `mbr_errors::ApiError` (the latter two behind feature `errors`).
- `MemoryJobQueue`, `MemoryKv`, `MemoryCache` take `mbr_testkit::Clock`; `Sealer` takes `mbr_seal::RandomSource` (prod) with an adapter impl for `mbr_testkit::FakeRandom` behind feature `testkit`.
- `Prefixed<S>` wraps any `BlobStore`; `S3BlobStore` applies `BucketPrefix.prefix` through it.
