# Data Model: GraphQL Axum Integration and Runtime Feature Flags

All public items live in `crates/mbr-graphql-axum` or `crates/mbr-flags`. Every type is `Send + Sync` unless noted; no `unsafe`; errors are `thiserror` `#[non_exhaustive]` enums with a crate `Result<T>` alias.

## mbr-graphql-axum

### GraphqlLimits
- `max_depth: NonZeroUsize` (default 12), `max_complexity: NonZeroUsize` (default 1000)
- `GraphqlLimits::from_env() -> Result<Self>`; `from_lookup(&impl mbr_config::Lookup) -> Result<Self>`; `Default`
- Validation: `GRAPHQL_MAX_DEPTH` / `GRAPHQL_MAX_COMPLEXITY` must parse as `usize >= 1`, else `GraphqlError::Config`.

### Toggles (internal, resolved in `finish()`)
- `introspection: Option<bool>` (builder) → env `GRAPHQL_INTROSPECTION` → `cfg!(debug_assertions)`
- `playground: Option<bool>` (builder) → env `GRAPHQL_PLAYGROUND` → `false`

### GraphqlApp / GraphqlAppBuilder<Q, M, S, St>
- `GraphqlApp::builder(schema_builder: SchemaBuilder<Q, M, S>) -> GraphqlAppBuilder`
- Builder setters: `.limits(GraphqlLimits)`, `.introspection(bool)`, `.playground(bool)`, `.path(&str)` (default `/graphql`), `.request_context(impl RequestContext)`, `.on_connection_init(impl ConnectionInitHook)`, `.schema_hash(&'static str)` (mounts `<path>/schema-hash`, sets `X-Contract-Hash`), `.upload(MultipartOptions)` [feature `upload`], `.flags::<F>()` [feature `flags`]
- `.finish() -> Result<GraphqlApp>`; `GraphqlApp { schema: Schema<Q,M,S>, router: Router<St> }` with `fn router(self) -> Router<St>`, `fn schema(&self) -> &Schema<Q,M,S>`, `fn sdl(&self) -> String`
- `finish()` errors: `GraphqlError::Config` (limits/toggles), never panics.

### RequestContext (trait)
- `fn extend(&self, parts: &http::request::Parts, req: async_graphql::Request) -> async_graphql::Request`
- `fn extend_async(&self, parts, req) -> impl Future<Output = Request> + Send` (default: calls `extend`)
- `DefaultContext` (unit struct): inserts `RequestId` if present in `parts.extensions`, always inserts a fresh `RequestCache`. Always runs first; app contexts chain after it.
- `RequestCache`: per-operation `TypeMap` stored by value in `async_graphql::Data`; `get::<T>() -> Option<T>` (T: Clone), `insert<T>(T)`, `get_or_insert_with<T>(f) -> T`, all taking `&self` (interior `std::sync::Mutex`) so resolvers use `ctx.data::<RequestCache>()?` directly. One instance per operation; a batch POST creates one per operation.

### ConnectionInitHook (trait, blanket impl for async closures)
- `fn on_init(&self, payload: serde_json::Value) -> impl Future<Output = Result<async_graphql::Data, ConnectionInitError>> + Send`
- `ConnectionInitError { reason: String }` with `ConnectionInitError::forbidden(reason)`; closes the socket with 4403 + reason.
- `AcceptAll` default hook returns empty `Data`.

### Error response shape (see contracts/graphql-handlers.md)
- `errors[i].extensions.code: String` — always present
- `errors[i].extensions.requestId: String` — present iff a `RequestId` was in request extensions
- `errors[i].extensions.status: u16` — passed through from 003 when the error came from `ApiError`
- Codes emitted by this crate: `QUERY_TOO_DEEP`, `QUERY_TOO_COMPLEX`, `INTERNAL`, plus `ApiError` codes upper-cased (`NOT_FOUND`, `FORBIDDEN`, `UNAUTHORIZED`, `BAD_REQUEST`, `CONFLICT`, `UNPROCESSABLE`, `TOO_MANY_REQUESTS`, `INTERNAL`).

### ExportSchemaArgs / run_export
- `ExportSchemaArgs { out: Option<PathBuf> }` (`clap::Args`, `--out <PATH>`)
- `run_export(sdl: &str, args: &ExportSchemaArgs) -> Result<()>`; writes LF + single trailing newline; atomic file write.

### ContractSdl (feature `contract`)
- `CanonicalSdl { lines: Vec<String> }` with `CanonicalSdl::parse(sdl: &str) -> Result<Self, ContractError>`, `fn text(&self) -> String` (sorted, `\n`-joined, trailing `\n`), `fn hash_hex(&self) -> String` (SHA-256 lowercase hex)
- `assert_sdl_matches(expected_sdl: &str, actual_sdl: &str) -> Result<(), ContractError>` → `ContractError::Mismatch { diff }` listing `-`/`+` fact lines
- `bless_or_assert(path: impl AsRef<Path>, actual_sdl: &str, env_var: &str) -> Result<(), ContractError>`
- `build::sdl_hash(path) -> Result<String, ContractError>` (emits cargo directives)

### GraphqlError (`#[non_exhaustive]`)
| Variant | Fields | Meaning |
|---|---|---|
| `Config` | `var: &'static str, reason: String` | invalid `GRAPHQL_*` value; `From<GraphqlError> for mbr_config::StartError` → exit 2 |
| `Io` | `path: PathBuf, source: std::io::Error` | export write failure |
| `Handler` | `reason: String` | handler setup failure (e.g. duplicate path) |

### ContractError (`#[non_exhaustive]`, feature `contract`)
| Variant | Fields | Meaning |
|---|---|---|
| `Parse` | `which: Side (Expected/Actual), source: async_graphql_parser::Error` | SDL does not parse |
| `Mismatch` | `diff: String` | canonical fact lines differ |
| `Read` | `path: PathBuf, source: io::Error, hint: String` | committed SDL missing/unreadable |
| `Write` | `path: PathBuf, source: io::Error` | bless/export write failed |
| `BlessInCi` | `var: String` | bless requested while `CI` is set |

## mbr-flags

### Flags (trait) and impl_flags!
- `trait Flags: Default + Serialize + DeserializeOwned + Send + Sync + 'static {}`
- `impl_flags!(MyFlags);` → `impl Flags for MyFlags {}`
- Convention: `#[derive(Default, Serialize, Deserialize)] #[serde(default)]` on the struct; field names are `snake_case` and are the flag names.

### FlagValue (enum, `#[non_exhaustive]`)
| Variant | Payload | From env | From file |
|---|---|---|---|
| `Bool` | `bool` | `true/false/1/0` | TOML/JSON bool |
| `Int` | `i64` | integer literal | integer |
| `Float` | `f64` | float literal | float |
| `Str` | `String` | anything else | string |
| `List` | `Vec<FlagValue>` | not addressable | array |
| `Table` | `BTreeMap<String, FlagValue>` | not addressable | table/object |
| `Null` | — | not addressable | null |
`FlagValue` converts to/from `serde_json::Value` (`From` both ways); `Partial = BTreeMap<String, FlagValue>` (top-level flag name → value).

### FlagsSource (trait)
- `fn load(&self) -> impl Future<Output = Result<Partial, FlagsError>> + Send`
- `fn changes(&self) -> Option<BoxStream<'static, ()>>` (default `None`)
- `fn name(&self) -> &'static str` (for tracing: `env` | `file` | `mem`)
- Object-safe wrapper `BoxSource` used inside the store.

### EnvSource
- `EnvSource::for_flags::<F: Flags>() -> Self` (process env), `for_flags_with::<F>(lookup: impl Lookup + 'static)`, `.prefix(&str)` (default `FLAG_`)
- Holds `keys: Vec<(String /*flag*/, String /*env var*/)>` and `kinds: BTreeMap<String, Kind>` derived from `F::default()`.

### FileSource
- `FileSource::new(path: impl Into<PathBuf>) -> Self`; format from extension (`toml` | `json`)
- [watch] `changes()` → `Some(stream)` from `notify` on the parent directory, filtered to `path`.

### MemSource
- `MemSource::new()`, `MemSource::from(Partial)`, `set(&self, key, FlagValue)`, `clear(&self, key)`, `replace(&self, Partial)`; `Clone` (shared inner `RwLock<Partial>`).

### ScopeOverrides<F, S> (trait)
- `fn overrides(&self, scope: &S) -> Option<Partial>`; `NoOverrides` default returns `None`.

### FlagStore<F> / FlagStoreBuilder<F, S>
- `FlagStore::<F>::builder() -> FlagStoreBuilder<F, ()>`; `.source(impl FlagsSource)` (repeatable, later wins), `.scope_overrides(impl ScopeOverrides<F, S>)`, `.finish() -> impl Future<Output = Result<Arc<FlagStore<F>>>>` (performs first reload; spawns watch tasks when `watch`)
- `snapshot(&self) -> Arc<F>`; `reload(&self) -> impl Future<Output = Result<Vec<String>>>` (changed field names); `subscribe(&self) -> tokio::sync::watch::Receiver<Arc<F>>`; `for_scope<S>(&self, scope: &S) -> Result<Arc<F>>`; `field_names(&self) -> &[String]`
- Invariants: `snapshot()` never blocks or allocates; a failed reload never changes the snapshot; `subscribe()` receivers observe every applied reload in order.

### Axum glue (feature `axum`)
- `FlagsSnapshot<F>(pub Arc<F>)` — request extension and GraphQL request data; `Deref<Target = F>`
- `Flags<F>(pub Arc<F>)` — `FromRequestParts<S>` where `Arc<FlagStore<F>>: FromRef<S>`; reuses `FlagsSnapshot<F>` from extensions when present, else snapshots once
- `FlagsLayer<F>` — tower layer inserting `FlagsSnapshot<F>` into request extensions

### testkit
- `assert_source_contract(source: impl FlagsSource, mutate: impl Fn(&str, FlagValue))` — loads, mutates one key through the adapter-specific closure, reloads and asserts the change; run for `MemSource`, `EnvSource` (HashMap lookup) and `FileSource` (tempfile).

### FlagsError (`#[non_exhaustive]`)
| Variant | Fields | Meaning |
|---|---|---|
| `Parse` | `source_name: &'static str, key: String, reason: String` | value does not fit the field's kind / file does not parse |
| `Read` | `path: PathBuf, source: io::Error` | file missing or unreadable |
| `UnsupportedFormat` | `path: PathBuf` | extension not `toml`/`json` |
| `Deserialize` | `source: serde_json::Error` | merged document does not deserialise into `F` |
| `Watch` | `path: PathBuf, reason: String` | watcher could not be installed |
| `NoStore` | — | `Flags<F>` extractor used without `FlagStore<F>` in state (500, programming error) |
`From<FlagsError> for mbr_config::StartError` → `Config` (exit 2).

### Tracing events
- `flags.reloaded` (`info`): `changed = [field, ...]`, `sources = n`
- `flags.reload_failed` (`warn`): `source = name`, `error.kind`, `error = %e` (no values)
- `graphql.execute` span: `graphql.operation.name`, `graphql.operation.type`, `request_id`
- `graphql.internal_error` (`error`): `request_id`, `error = %original`
