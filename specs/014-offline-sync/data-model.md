# Data Model: Offline-First Capture and Sync

Public types for the three crates and the TS package. The rules behind them are in
[research.md](research.md) and the wire shapes in [contracts/](contracts/).

## mbr-offline (pure core)

| Type | Fields / shape | Rules |
|---|---|---|
| `Attempt` | `status: Option<u16>` (`None` = network error), `timed_out: bool`, `starved: bool`, `content_type: Option<String>`, `expect: Expect` (`Json \| None \| Any`), `retry_after: Option<String>`, `problem_code: Option<String>`, `detail: Option<String>` (problem `detail`/`title`), `now_ms: i64`, `allowed: bool`, `stale_contract: bool` | Built by each sender; serde camelCase on the WASM/TS side. A timeout is checked before the network rule, so a timed-out attempt reports `timeout` |
| `SendOutcome` | `Done` \| `Retry { after_ms: Option<u64>, network: bool, reason: String }` \| `Hold { reason: HoldReason, detail: Option<String> }` \| `Rejected { status: u16, code: Option<String>, reason: String }` | `#[non_exhaustive]`; serde tag `kind` |
| `HoldReason` | `Unauthenticated` \| `Forbidden` \| `NotAllowed` \| `StaleContract` \| `Policy` | `Policy` = held by an `Override`; its text goes in `detail` |
| `Override` | `status: u16`, `outcome: OverrideOutcome` (`Retry \| Hold \| Rejected`), `reason: String` | Applied before the default table; the reason is copied into the outcome (FR-010) |
| `Backoff` | `base_ms = 500`, `cap_ms = 15_000`, `max_exponent = 5` | `delay(failures, jitter) = min(cap, base·2^min(failures, max_exponent)) · (0.5 + jitter)`; `jitter ∈ [0, 1)` |
| `LimiterConfig` | `start = 4`, `min = 1`, `max = 6` | `min ≤ start ≤ max`, `min ≥ 1`, else `OfflineError::InvalidConfig` |
| `Limiter` | `limit`, `streak` | `success()`: `streak += 1`; on `streak ≥ limit`: `streak = 0`, `limit = min(max, limit + 1)`. `failure()`: `streak = 0`, `limit = max(min, ⌊limit/2⌋)`. A chunk aborted because its file was held counts as success |
| `Meter` | window `10_000 ms`, samples `(at_ms, bytes)` | `rate()` = `None` with < 2 samples, else `total·1000 / max(1000, now − first)` B/s; samples older than the window are evicted |
| `TimeoutRule` | `floor_bps = 3_500`, `slack = 4.0`, `min_ms = 30_000`, `max_ms = 300_000` | `timeout(bytes, rate)`: `max_ms` when `rate` is `None`, else `clamp(bytes / max(rate, floor) · slack · 1000, min, max)`. `starved(rate) = rate < floor` |
| `ChunkPlan` | `size: u64`, `chunk_size: u32`, `chunks: u32`, `fn range(n) -> (start, end)` | `chunks = ⌈size / chunk_size⌉`; `size = 0` → `OfflineError::EmptyFile`; the last chunk may be short |
| `Crc32` | streaming `update(&[u8])`, `finish() -> u32`; `crc32_hex(u32) -> String` | IEEE; lowercase hex, zero-padded to 8; `"123456789"` → `cbf43926` |
| `upload_id(key, size, modified_ms, chunk_size) -> String` | | SHA-256 over `key \0 size_le64 \0 modified_i64_le \0 chunk_size_le32 \0`, hex of first 12 bytes (24 chars) |
| `OfflineError` | `InvalidConfig`, `EmptyFile`, `InvalidRetryAfter` | `#[non_exhaustive]` |

## mbr-idempotency

| Type | Fields / shape | Rules |
|---|---|---|
| `IdempotencyKey` | newtype over `String` | 1–255 bytes, visible ASCII (`0x21..=0x7E`) |
| `RecordKey` | `principal: String`, `key: IdempotencyKey` | |
| `Fingerprint` | `[u8; 32]` | SHA-256 of `method \n path?query \n body` |
| `StoredResponse` | `status: u16`, `headers: Vec<(HeaderName, HeaderValue)>` (allow-list `content-type`, `location`, `etag`), `body: Bytes` | `body.len() ≤ max_body` |
| `Record` | `fingerprint`, `state: InFlight { leased_until } \| Done(StoredResponse)`, `expires_at` | |
| `Claim` | `Fresh` \| `InFlight` \| `Replay(StoredResponse)` \| `Mismatch` | Result of one atomic store step |
| `IdempotencyStore` (port) | `claim(&RecordKey, Fingerprint, now, lease, ttl) -> Claim`; `complete(&RecordKey, StoredResponse, expires_at)`; `release(&RecordKey)`; `sweep(now) -> u64` | RPITIT, `Send` futures; `MemIdempotencyStore` (always), `PgIdempotencyStore` (`postgres`) |
| `IdempotencyLayer<S>` | builder: `new(store)`, `.ttl(24 h)`, `.lease(60 s)`, `.max_body(1 MiB)`, `.require(false)`, `.clock(…)` | `#[must_use]` builder methods |
| `Created<T>` (`postgres`) | `value: T`, `again: bool` | `FromRow`: reads `again`, rest is `T` |
| `IdempotencyError` | `InvalidKey`, `BodyTooLarge`, `Store(String)`, `Database(..)` (`postgres`) | `#[non_exhaustive]`; mapped to problem bodies by the layer |

**Record lifecycle**: `(none) → InFlight → Done → (expired, swept)`; `InFlight → (released)`
on 5xx, transient 4xx, handler error or oversize body; `InFlight` past `leased_until` is
reclaimed by the next claim.

## mbr-resumable

| Type | Fields / shape | Rules |
|---|---|---|
| `StartRequest` | `scope: String`, `name: String`, `size: u64`, `modified: i64` (ms) | `name`: 1–255 bytes, no `/`, `\`, NUL or control chars, not `.`/`..`; `scope`: 1–200 bytes of `[A-Za-z0-9._/-]`, no `..` segment; `size > 0` and `≤ max_size` (default 20 GiB) |
| `Manifest` | `id`, `key` (`scope/name`), `stored_key`, `size`, `chunk_size`, `chunks`, `state`, `error: Option<String>`, `skipped: bool`, `created_ms` | Written to `manifest.json.tmp` then renamed |
| `UploadState` | `Receiving` \| `Storing` \| `Done` \| `Failed` | serde lowercase |
| `UploadStatus` (wire) | `Manifest` minus `created_ms`, plus `received: Vec<u32>` (sorted) | |
| `Store` (port) | `size(&str) -> Option<u64>`; `put_file(&str, &Path)` | RPITIT; `MemStore` (`mem`, failure injection), `BlobStoreSink<B: BlobStore>` (`blob`) |
| `Uploads<S>` | builder: `new(staging_root, store)`, `.chunk_size(1 MiB)` (clamped 1–64 MiB), `.max_size(..)`, `.store_attempts(5)`, `.store_backoff(2 s)` (doubling), `.sweep_after(14 d)`, `.clock(..)` | Methods `start`, `put_chunk`, `status`, `complete`, `sweep` |
| `ResumableError` | `BadRequest(String)`, `NotFound`, `Store(String)`, `Io(io::Error)` | `#[non_exhaustive]`; HTTP 400 / 404 / 502 / 500 |

**Upload state machine**:

```text
start ─► Receiving ──complete (all chunks)──► Storing ──store ok──► Done
              ▲                                   │
              └──── put_chunk / complete ◄──── Failed ◄──store failed after N attempts
start (store already has key at same size) ─► Done { skipped: true }
```

- `put_chunk` is accepted in `Receiving` and `Failed`; in `Storing`/`Done` it is a no-op 204.
- `complete` in `Done` or `Storing` returns the status unchanged; in `Receiving` with missing
  chunks it is a 400 listing up to 20 of them.
- Name collisions: when the store holds `key` at a different size, `stored_key` becomes
  `name-2.ext`, `-3`, … up to 999, then 400.
- On `Done` every staged file except `manifest.json` is deleted; on `Failed` the joined `data`
  is deleted and the parts are kept.
- `sweep(now)` deletes upload directories older than `sweep_after`, skipping `Storing`.

## @mbround18/offline (TS)

| Type | Shape | Rules |
|---|---|---|
| `OutboxItem<P>` | `{ id, seq, key, kind, payload: P, idempotencyKey, contract?, createdAt, attempts, lastError?, state: "pending" \| "held", hold?: { reason, detail } }` | `id` = UUID v7 (client); `seq` monotonic per outbox; `idempotencyKey` = caller-derived or `id` |
| `RejectedItem<P>` | `OutboxItem<P>` + `{ rejectedAt, status, code?, reason }` | Kept until `dismiss(id)` (FR-023) |
| `StoredFile` | `{ deviceKey, scope, name, size, lastModified, blob: Blob, uploadId?, addedAt }` | `deviceKey = "{scope}/{name}\|{size}\|{lastModified}"`; deleted on `done`/`skipped` |
| `UploadItem` | `{ uid, deviceKey, name, size, state, sent, total, error?, uploadId? }` | `state`: `queued \| preparing \| uploading \| storing \| done \| skipped \| failed \| held` |
| `DeviceStore` (port) | `put(store, value)`, `get(store, key)`, `delete(store, key)`, `list(store)`, `clear(store)` | stores: `outbox`, `rejected`, `files`; rejects with `StorageFullError` on quota |
| `Lock` (port) | `run<T>(fn: () => Promise<T>): Promise<T \| undefined>` | `undefined` = another tab holds it |
| `Policy` (port) | `ready: Promise<void>`, `classify(attempt)`, `retryDelayMs(outcome, failures, jitter)`, `backoffMs(failures, jitter)`, `limiter(cfg)`, `meter()`, `chunkTimeoutMs(bytes, rate)`, `starved(rate)`, `chunkPlan(size, chunkSize)`, `crc32(bytes)`, `crc32Stream()`, `uploadId(key, size, modifiedMs, chunkSize)` | Implemented by `wasmPolicy({ load?, overrides? })`; tests use `scriptedPolicy()` from `@mbround18/offline/testing` |
| `Ports` | `{ clock: { now(): number }, sleep(ms, signal?): Promise<void>, random(): number }` | Real defaults; injected in tests |
| `QueueStats` | `{ pending, held, rejected, oldestAgeMs, sending, rateBps \| null, parallel, policy: "loading" \| "ready" \| "unavailable" }` | What `useQueue` and the metrics read |
