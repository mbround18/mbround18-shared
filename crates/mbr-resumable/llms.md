## Purpose
Server half of the resumable upload protocol (spec 014, `contracts/resumable-http.md`): large files arrive as CRC-checked chunks, in any order and in parallel, survive page reloads, server restarts and a change of device, and are handed to a `Store` exactly once. `Uploads::builder(staging_root, store)` stages chunks on local disk (`<root>/<id>/<n>.part`, written to a temp file, synced, then renamed; `manifest.json` written by temp file and rename). `start(StartRequest { scope, name, size, modified })` returns an `UploadStatus` (`mbr_offline`) whose `id` is `mbr_offline::upload_id("{scope}/{name}", size, modified, chunk_size)`, so the same file finds the same upload anywhere. If the store already holds the key at the same size the upload is `done` with `skipped: true`; at a different size `stored_key` becomes `name-2.ext`, `-3`, … `-999`, then 400. `put_chunk(id, n, bytes, crc32)` (no-op once `storing`/`done`), `status(id)` (sorted `received`), `complete(id)` (400 listing up to 20 missing chunks; otherwise joins the parts and stores in the background with `store_attempts` (5) tries and doubling `store_backoff` (2 s, 4 s, 8 s, …); after the last failure the state is `failed` with `error`, the parts are kept, and the next `complete` retries). On `done` only `manifest.json` stays. `sweep(now)` / `sweep_every(period)` delete uploads older than `sweep_after` (14 d), never one that is `storing`. Builder: `.chunk_size(1 MiB)` (clamped to 1–64 MiB; a resumed upload keeps its own whole-MiB chunk size), `.max_size(20 GiB)`, `.store_attempts`, `.store_backoff`, `.sweep_after`, `.clock(Arc<dyn Clock>)`, `.metrics(UploadMetrics::register(&registry)?)` (`upload_bytes_total`, counting accepted chunk bytes). Spans `resumable.start|chunk|complete|store` record `outcome`. With `axum`, `router(uploads)` / `router_with(uploads, RouterOptions::default().authorize(|parts, scope| ..))` serves `POST /`, `GET /{id}`, `PUT /{id}/chunks/{n}` (raw body, `x-crc32: <8 hex>`, 204), `POST /{id}/complete`; every error is `application/problem+json` with a code from `codes` (`upload-invalid` 400, `upload-not-found` 404, `upload-chunk-too-large` 413 for bodies over the upload's chunk size + 64 KiB, `upload-store-unavailable` 502, `upload-internal` 500).

## When not to use
- Do not use it for small files that fit one request; a plain `POST` (with `mbr-idempotency`) is simpler.
- Do not point more than one replica at different staging roots for the same uploads; the staging directory and its lock are per process. Run one writer per staging root (or a shared volume with one replica).
- Do not put the staging root on tmpfs or an ephemeral volume if uploads must survive a pod restart.
- Do not use `MemStore` in production; it holds every stored file in memory and exists for tests.
- Do not rely on `authorize` alone for authentication; it checks a request against an upload's scope, after your own auth layer.
- Do not expect content-type sniffing or virus scanning; the bytes are stored as received.

## Features
- (default): `Uploads`, the `Store` port, staging, sweep, metrics. No Axum (`make deps-check` asserts it).
- `mem`: `MemStore` (clones share state; `insert`, `get`, `puts(key)`, `attempts()`, failure injection with `fail_puts(n)` / `fail_sizes(n)`).
- `blob`: `BlobStoreSink<B: BlobStore>`, storing through any `mbr-blob-core` store (`head` for size, streamed `put` with the exact size).
- `axum`: `router`, `router_with`, `RouterOptions`, `From<ResumableError> for ApiError`.

## Environment
None. The staging root, chunk size, limits, retries and sweep age are builder settings.

## Wiring example
```rust
use std::sync::Arc;
use std::time::Duration;
use axum::Router;
use mbr_errors::ApiError;
use mbr_resumable::{BlobStoreSink, RouterOptions, UploadMetrics, Uploads, router_with};

let uploads = Uploads::builder("/var/lib/app/uploads", BlobStoreSink::new(blobs.clone()))
    .chunk_size(1 << 20)
    .max_size(20 << 30)
    .metrics(UploadMetrics::register(&registry)?)
    .build()?;
tokio::spawn(uploads.clone().sweep_every(Duration::from_secs(3600)));

let options = RouterOptions::default().authorize(|parts, scope| {
    let principal = parts.extensions.get::<CurrentPrincipal>().ok_or_else(|| ApiError::unauthorized("auth-required", "sign in"))?;
    if principal.can_write(scope) { Ok(()) } else { Err(ApiError::forbidden("upload-forbidden", "not your scope")) }
});
let app = Router::new()
    .nest("/api/uploads", router_with(uploads, options))
    .layer(PrincipalLayer::new(auth_state)); // auth outside, so the principal is set
```

## Test adapter
`MemStore::new()` with `Uploads::builder(tempfile::tempdir()?.path(), store.clone())` covers every rule: `store.fail_puts(n)` / `store.fail_sizes(n)` inject store failures, `#[tokio::test(start_paused = true)]` makes the 2 s / 4 s / 8 s backoff instant and exact, and `.clock(Arc::new(FakeClock::epoch()))` with `uploads.sweep(clock.now())` drives the sweep. Build a new `Uploads` over the same staging root to simulate a restart. HTTP tests drive `router(uploads)` with `tower::ServiceExt::oneshot`. `tests/simulation.rs` runs 1,000 seeded sequences of shuffled, duplicated, dropped and corrupt chunks, restarts and flaky stores.
