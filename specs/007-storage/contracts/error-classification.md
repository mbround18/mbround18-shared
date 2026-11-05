# Contract: Error classification

Three error enums, one HTTP mapping each. `is_retryable()` is `true` only for `Unavailable` variants. All enums are `#[non_exhaustive]`; `Other` carries the source for logging and is never shown to clients.

## StoreError (mbr-store-core)

| StoreError | code | HTTP | retryable |
|---|---|---|---|
| `Conflict { constraint }` | `conflict` | 409 | no |
| `NotFound` | `not_found` | 404 | no |
| `InvalidCursor` | `invalid_cursor` | 400 | no |
| `Unavailable(reason)` | `unavailable` | 503 | yes |
| `MigrationDrift { version }` | `internal` | 500 | no |
| `Config(msg)` | `internal` | 500 | no |
| `Other(source)` | `internal` | 500 | no |

500s go through `ApiError::internal(cause)` so the cause is logged exactly once and hidden (003 FR-002). `Conflict` message is `"conflict"`; the constraint name is kept in the `StoreError` for logs but not in the response body.

### From `sqlx::Error` (`mbr_store_postgres::classify`)

Order of evaluation:

1. `Database(e)`:
   - `e.kind()` = `UniqueViolation` → `Conflict { constraint: e.constraint() }`
   - `e.kind()` = `ForeignKeyViolation` → `Conflict { constraint }`
   - SQLSTATE `40001` serialization_failure, `40P01` deadlock_detected → `Unavailable("serialization")`
   - SQLSTATE class `08` (connection_exception…), `53300` too_many_connections, `57P01` admin_shutdown, `57P02` crash_shutdown, `57P03` cannot_connect_now, `57014` query_canceled → `Unavailable(<sqlstate>)`
   - SQLSTATE `42704` undefined_object or `22023` invalid_parameter_value **when raised by the after_connect hook** → `Config("SET ROLE <role> failed: <sqlstate>")`
   - SQLite extended codes: `2067` (`SQLITE_CONSTRAINT_UNIQUE`), `1555` (`SQLITE_CONSTRAINT_PRIMARYKEY`) → `Conflict`; `787` (`SQLITE_CONSTRAINT_FOREIGNKEY`) → `Conflict`; `5` BUSY, `6` LOCKED → `Unavailable`
   - otherwise → `Other(e)`
2. `RowNotFound` → `NotFound`
3. `PoolTimedOut` → `Unavailable("pool_timeout")`; `PoolClosed` → `Unavailable("pool_closed")`; `Io(_)` → `Unavailable("io")`; `Tls(_)` → `Unavailable("tls")`; `Protocol(_)` → `Unavailable("protocol")`; `WorkerCrashed` → `Unavailable("worker")`
4. `Migrate(e)`: `MigrateError::VersionMismatch(v)` → `MigrationDrift { version: v }`; others → `Other`
5. `Configuration(_)` → `Config("invalid database configuration")` (source text dropped: it can contain the URL)
6. everything else (`TypeNotFound`, `ColumnNotFound`, `Decode`, `Encode`, …) → `Other(e)`

Not mapped on purpose (stay `Other` → 500): `23502` not_null_violation, `23514` check_violation, `22P02` invalid_text_representation. These are programming or validation errors that handlers should catch before the database does; slam's 400 mapping is recorded as a candidate `Invalid` variant for a later spec.

### From `mongodb::error::Error` (`mbr_store_mongo::classify`)

| Condition | StoreError |
|---|---|
| `ErrorKind::Write(WriteFailure::WriteError(w))` with `w.code == 11000` | `Conflict { constraint: index name parsed from message }` |
| `ErrorKind::BulkWrite(b)` with any write error code 11000 | `Conflict` |
| `ErrorKind::ServerSelection { .. }`, `ErrorKind::Io(_)`, `ErrorKind::ConnectionPoolCleared { .. }` | `Unavailable` |
| `error.contains_label("RetryableWriteError")` or `("TransientTransactionError")` | `Unavailable` |
| `ErrorKind::Authentication { .. }` | `Config("mongodb authentication failed")` |
| `ErrorKind::InvalidArgument { .. }` during `connect` | `Config("invalid mongodb uri")` |
| otherwise | `Other` |

Mongo URIs are never echoed: `Config` messages are fixed strings.

## BlobError (mbr-blob-core, feature `errors`)

| BlobError | code | HTTP | retryable |
|---|---|---|---|
| `NotFound` | `not_found` | 404 | no |
| `AlreadyExists` | `already_exists` | 409 | no |
| `InvalidKey(_)` | `invalid_key` | 400 | no |
| `TooLarge { limit }` | `too_large` | 413 | no |
| `Unavailable(_)` | `unavailable` | 503 | yes |
| `Unsupported(_)`, `Config(_)`, `Other(_)` | `internal` | 500 | no |

### From `object_store::Error`

`NotFound` → `Ok(None)` for `get`/`get_range`/`head`, `BlobError::NotFound` for `copy`; `AlreadyExists`, `Precondition` → `AlreadyExists`; `InvalidPath` → `InvalidKey`; `NotImplemented` → `Unsupported`; `Generic`/`Timeout`/`JoinError` whose source is an I/O or HTTP transport error → `Unavailable`; `Unauthenticated`, `PermissionDenied` → `Config` (fixed string, no URL); others → `Other` after `scrub_url` on the message.

### From `std::io::Error` (fs)

`NotFound` → `Ok(None)`/`NotFound` as above; `AlreadyExists` → `AlreadyExists`; `PermissionDenied`, `StorageFull`, `ReadOnlyFilesystem` → `Unavailable(kind)`; others → `Other`.

## CacheError (mbr-cache-redis, feature `errors`)

| CacheError | code | HTTP | retryable |
|---|---|---|---|
| `Unavailable(_)` | `unavailable` | 503 | yes |
| `InvalidKey(_)` | `invalid_key` | 400 | no |
| `Serde(_)`, `Config(_)`, `Other(_)` | `internal` | 500 | no |

### From `redis::RedisError`

`is_io_error()`, `is_timeout()`, `is_connection_dropped()`, `is_connection_refusal()`, `is_cluster_error()`, `kind() == TryAgain | BusyLoadingError | MasterDown` → `Unavailable(kind name)`; `AuthenticationFailed`, `InvalidClientConfig` → `Config` (fixed string); `TypeError`/`ResponseError` → `Other`.

## Test obligations

- `tests/classify.rs` in each adapter crate constructs representative errors (sqlx: via `sqlx::error::BoxDynError` and a fake `DatabaseError` impl; mongo: `Error::from(ErrorKind::...)`; redis: `RedisError::from((ErrorKind, &str))`) and asserts the table above, including `is_retryable()` and the `ApiError` status/code.
- No test asserts on `Display` text of `Other` beyond "does not contain the connection string".
