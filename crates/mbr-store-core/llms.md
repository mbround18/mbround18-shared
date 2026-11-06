## Purpose
Driver-free storage core shared by every `mbr-store-*` adapter: `StoreError` (`NotFound`, `Conflict`, `InvalidCursor`, `Unavailable`, `Config`, `Other`) with `code()`/`is_retryable()` and an `ApiError` mapping; opaque keyset paging (`Cursor::encode`/`decode`, `Keyset`, `Limit`, `Page { items, next_cursor }`); the `KvStore<V>` port (`put` with optional TTL, `get`, `delete`, `list_prefix` paged by cursor) and the `JobQueue<P>` port (`enqueue` with `run_at`, `claim(kind, lease)` with `SKIP LOCKED` semantics, `complete`, `fail` with `Backoff`). Adapters in `mbr-store-postgres` and `mbr-store-mongo` re-export these so import paths stay stable.

## When not to use
- Do not implement `KvStore`/`JobQueue` over a driver here; this crate never links a database client. Put adapters in their own `mbr-store-<backend>` crate and run the `mbr-store-testkit` suites.
- Do not use `MemoryKv`/`MemoryJobQueue` in production; they are process-local fakes driven by an injected `Clock`.
- Do not hand `Cursor` strings to users as stable identifiers; they encode the keyset and a version byte and are rejected as `InvalidCursor` after a schema change.

## Features
- `mem`: `MemoryKv<V, C: Clock>` and `MemoryJobQueue<P, C: Clock>`, cloneable handles over one shared state, for tests and local development.

## Environment
None; adapters read `DatabaseConfig` from `mbr-config`.

## Wiring example
```rust
use std::time::Duration;
use mbr_store_core::{JobQueue, KvStore, Limit, MemoryJobQueue, MemoryKv, Backoff};
use mbr_testkit::SystemClock;

async fn demo() -> mbr_store_core::Result<()> {
    let kv = MemoryKv::<serde_json::Value, _>::new(SystemClock);
    kv.put("tenant/42", serde_json::json!({"plan": "pro"}), Some(Duration::from_secs(3600))).await?;
    let page = kv.list_prefix("tenant/", Limit { value: 100 }, None).await?; // page.next_cursor continues
    assert_eq!(page.items.len(), 1);

    let jobs = MemoryJobQueue::<serde_json::Value, _>::new(SystemClock);
    let id = jobs.enqueue("email", serde_json::json!({"to": "a@example.com"}), None).await?;
    if let Some(job) = jobs.claim(&["email"], Duration::from_secs(30)).await? {
        match send(&job.payload).await {
            Ok(()) => jobs.complete(job.id).await?,
            Err(e) => jobs.fail(job.id, Backoff::default(), &e.to_string()).await?,
        }
    }
    let _ = id;
    Ok(())
}
# async fn send(_: &serde_json::Value) -> Result<(), std::io::Error> { Ok(()) }
```

## Test adapter
`MemoryKv` and `MemoryJobQueue` (feature `mem`) take a `FakeClock`, so TTL expiry, lease expiry and backoff are asserted by advancing time. `mbr_store_testkit::kv_conformance!` and `job_queue_conformance!` run the same rows against any adapter; `tests/cursor.rs` covers cursor round-trips and every `InvalidCursor` rejection.
