# Research: Offline-First Capture and Sync

Decisions for [plan.md](plan.md). Each entry: Decision, Rationale, Alternatives.

Every offroad fact below was read from `~/development/offroad` on 2026-11-07, in these files:
- `packages/uploader/src/queue.ts` and `queue.test.ts`;
- `crates/showcase-upload/src/lib.rs`;
- `apps/admin/src/{persist.ts, useQueue.ts, Leads.tsx}`;
- `apps/admin/public/sw.js`;
- `packages/telemetry/src/index.ts`.

Three of them correct the spec's summary:
- there is no throughput floor in offroad (R4);
- the client never derives the upload id (R6);
- the leads outbox sends no idempotency key and has no cross-tab lock (R7, R9).

## R1. Getting the Rust policy into the browser

- **Decision**:
  - `mbr-offline` has a `wasm` feature with wasm-bindgen exports: `classify`, `backoffMs`,
    `chunkTimeoutMs`, `Limiter` (class), `Meter` (class), `chunkPlan`, `crc32` (with a
    streaming `Crc32` class) and `uploadId`.
  - `make offline-wasm` runs:

    ```sh
    wasm-pack build crates/mbr-offline --target web --out-dir ../../packages/offline/wasm \
      --out-name mbr_offline --release -- --features wasm
    ```

    The output is gitignored (`**/pkg/` does not match it, so `packages/offline/wasm/` is added
    to `.gitignore`).
  - `@mbround18/offline` loads it with `createLazyWasm(() => import("@mbround18/offline-wasm"))`.
    Apps alias that specifier with 012's `viteWasmAlias`, which falls back to `src/wasm-stub.ts`
    when the build is missing.
  - The stub's `init` rejects with `Error("mbr-offline WASM not built: run make offline-wasm")`.
  - Without the build, `enqueue` and the device store still work. `flush()` waits on
    `policy.ready`, so the outbox reports `policy: "unavailable"` and holds everything. Nothing
    is lost and nothing is sent by a second implementation.
  - `make e2e` depends on `offline-wasm`, and the CI `e2e` job installs wasm-pack (pinned
    `taiki-e/install-action`).
- **Rationale**:
  - Spec decision 1 requires one implementation.
  - Enqueue is the latency-critical path, and it touches only IndexedDB. Flushing is already
    asynchronous and network-bound, so a one-off WASM init (~10 ms) there is invisible.
  - The alias-plus-stub pattern is 012's, so typecheck and lint pass without wasm-pack.
- **Alternatives**:
  - **Commit the `.wasm`**: binary drift in git, and a stale build could silently disagree with
    the Rust source.
  - **Generate TS from Rust** (FR-012's fallback): two implementations. The fixture table would
    catch drift, but only for the cases listed.
  - **A TS stub with real logic**: the same problem, hidden.

## R2. One fixture table on both sides (SC-001)

- **Decision**: `crates/mbr-offline/fixtures/policy.json` is an array of named cases, in the
  format given in [contracts/policy.md](contracts/policy.md). Three runners read it:
  1. `tests/fixtures.rs` reads it natively (part of `cargo test`).
  2. `tests/wasm.rs` (`wasm_bindgen_test`, `include_str!` of the same file) runs it through the
     wasm32 build: `make offline-wasm-test` runs `wasm-pack test --node -- --features wasm`.
  3. `packages/offline/src/policy.fixtures.test.ts` imports the JSON and calls the
     `--target nodejs` build at `packages/offline/wasm-node/`, which the same make target
     produces. It uses `describe.skipIf(!built)` and prints the make target when it skips.

  CI runs `offline-wasm-test` in the `bindings + wasm` job, so all three runners run there.
- **Rationale**:
  - The native and wasm32 runs prove the compiled policy is the same.
  - The vitest run proves the JS glue (serde-wasm-bindgen shapes, `undefined` versus `null`)
    matches what the TS code passes in.
- **Alternatives**:
  - Playwright running the table in a page: slower, and it adds nothing over Node for pure
    functions.

## R3. tus 1.0 compared (FR-033)

- **Decision**: do not adopt tus. Keep offroad's `start` / `put_chunk` / `status` /
  `complete`.
- **Comparison**:

  | Need | tus 1.0 | Offroad protocol |
  |---|---|---|
  | Out-of-order, parallel chunks | Core is one sequential `PATCH` stream at `Upload-Offset`. Parallelism needs the `concatenation` extension: N partial uploads, then a final `POST` that concatenates them. | Native: `PUT /chunks/{n}`, any order |
  | Per-chunk integrity | `checksum` extension (`Upload-Checksum: crc32 <base64>`); crc32 is not in the required set (sha1 is) | `x-crc32` on every chunk |
  | Find an upload again from the file, on another device | Not specified: the client must remember the upload URL | The id is derived from the file and scope; `start` returns the same upload |
  | What the server already has | `HEAD` gives one offset | `status` gives the received bitmap |
  | Server copies to object storage with retries, client polls | Not specified | `complete` plus a `storing` state |
  | Client libraries | tus-js-client, Uppy | Ours: about 400 lines, ported and tested |

- **Rationale**: tus covers the transport but not the two properties that made offroad work at
  SEMA: parallel out-of-order chunks on a choking link, and resume by file identity across
  devices. Adding both through extensions is more protocol, not less.
- **Alternatives**: tus with `concatenation` + `checksum` + a custom lookup endpoint (three
  moving parts to match one); S3 multipart presigned uploads (puts the device on the object
  store's network path, and needs CORS and credentials per part).

## R4. Chunk timeout and the throughput floor (US2.4)

- **Decision**: a new rule; offroad has only a fixed `timeout: 300000` and a comment working
  out about 3.5 KB/s for 1 MiB chunks.
  - **The timeout** is
    `chunk_timeout(bytes, rate) = clamp(bytes / max(rate, floor) × slack, min, max)`.
    - Defaults: `floor = 3_500` B/s, `slack = 4`, `min = 30 s`, `max = 300 s`.
    - With no rate yet (fewer than two `Meter` samples), use `max`. For 1 MiB at the floor this
      gives 300 s, which is offroad's value.
  - **Starved**: a link is starved when the measured rate is below the floor. While starved:
    - a chunk timeout is a network-class `Retry`, so it never uses up the item's `tries`;
    - the queue starts no new file, so in-flight files finish first.
  - **Limiter**: every timeout still counts as a `Limiter` failure (it halves), because a link
    choking on parallel streams is exactly what AIMD is for.
- **Rationale**: a fixed long timeout wastes minutes on a dead socket at decent rates, and a
  short one kills chunks that would finish on a crawl. Deriving it from the rate, with a floor,
  keeps both cases bounded.
- **Alternatives**: offroad's fixed 300 s (works, but a dead connection costs 5 minutes); a
  separate "stall" detector based on bytes progressed (fetch has no upload progress events, so
  it cannot be observed).

## R5. Policy details

- **Decision** ([contracts/policy.md](contracts/policy.md) is the table):
  - **409**:
    - `Retry` when the problem body's `code` is `idempotency-in-progress` or `locked`, or when
      there is no problem body;
    - `Rejected` for any other problem code (a real conflict).

    This resolves the offroad split: the leads outbox kept every 409, while uploads dropped
    them.
  - **Captive portal**: a 2xx whose content type does not match the attempt's
    `expect` (`json` or `none`) is a network-class `Retry`. So is any 3xx that reaches the
    caller (`redirect: "manual"`, used by the senders).
  - **`Retry-After`**: accepted as delta-seconds or as an HTTP-date. The date form is resolved
    against the attempt's `now`, so the function stays pure. The delay is the larger of
    `Retry-After` and the computed backoff, capped at 1 h.
  - **Holds**:
    - `Unauthenticated` (401);
    - `Forbidden` (403);
    - `NotAllowed` (the caller's `allowed()` veto, passed in as an input);
    - `StaleContract` (the item's 012 contract hash differs from the running app's).

    A hold is surfaced in the UI and never dropped.
  - Queues may override per status. An override is an explicit
    `{ status, outcome, reason }` entry, and its reason is recorded with every decision.
- **Alternatives**: retrying every 409 (an infinite loop on a genuine conflict); rejecting
  every 409 (drops work while a concurrent send is in flight).

## R6. Upload ids

- **Decision**:
  - **The server derives the id**, using offroad's formula:
    - SHA-256 over `key \0 size_le \0 modified_i64_le \0 chunk_size_le \0`, as hex of the first
      12 bytes (24 chars);
    - `key` is `"{scope}/{name}"`, so the scope (for example an event) is in it.
  - **Resume at another chunk size**: `start` also tries the ids at the other allowed chunk
    sizes, so an upload begun at a different size resumes at its own size.
  - **The derivation lives in `mbr_offline::upload_id`**, which the server uses and the WASM
    exports. The client's copy is only for display: the id in the `start` response is
    authoritative.
  - **The device store keys files by `deviceKey = "{scope}/{name}|{size}|{lastModified}"`**
    (offroad's `persist.ts` key). This does not depend on the chunk size, which the server
    chooses.
- **Rationale**: the server picks the chunk size (it can change between deploys), so only the
  server can name the upload. A content hash of the bytes would mean reading 2 GB on a phone
  before the first byte is sent.
- **Alternatives**: a client UUID (no resume across devices); hashing file contents (too slow
  on large video).

## R7. Idempotency layer semantics (FR-040)

- **Decision** ([contracts/idempotency.md](contracts/idempotency.md)):
  - **Which requests**: unsafe methods only (`POST`, `PUT`, `PATCH`, `DELETE`). Without the
    header, a request passes through untouched, unless `.require(true)`, which answers 400.
  - **Key**: 1–255 visible ASCII characters; anything else is a 400.
  - **Record key**: `(principal, key)`. The principal comes from `CurrentPrincipal` (feature
    `auth`), or is `"anonymous"`.
  - **Fingerprint**: SHA-256 of method, path and query, and body. The body is buffered up to
    `max_body` (default 1 MiB); a larger body is a 413.
  - **Claim**, in one atomic store step:
    1. No record: insert `InFlight { fingerprint, leased_until }`, run the handler.
    2. A record with a different fingerprint: 422, problem code `idempotency-key-reused`.
    3. `InFlight` with an unexpired lease: 409 `idempotency-in-progress` (`Retry` in R5).
       An expired lease is taken over; default lease 60 s.
    4. `Done`: replay the stored status, the allow-listed headers (`content-type`, `location`,
       `etag`) and the body, plus `Idempotent-Replayed: true`.
  - **Which responses are stored**: 2xx, and 4xx except 401, 403, 408, 409, 425 and 429. For a
    5xx, a transient 4xx, a handler error or a body over `max_body`, the claim is **released**,
    so a retry runs the handler again.
  - **Expiry**: records expire after the TTL (default 24 h). `sweep(now)` deletes expired ones;
    the app schedules it.
- **Rationale**:
  - The behaviour follows the IETF `Idempotency-Key` header draft and Stripe's semantics.
  - Not storing transient failures matters: offline clients retry, and a cached 503 would
    poison every retry.
- **Alternatives**: storing everything (replays 503s forever); no fingerprint (the same key
  reused with a different body silently returns the wrong result).

## R8. Postgres store and the natural-key helper (FR-041)

- **Decision**:
  - **Table**: `mbr_idempotency`:
    - `principal text`, `key text`, primary key `(principal, key)`;
    - `fingerprint bytea`, `state smallint`;
    - `status smallint`, `headers jsonb`, `body bytea`;
    - `leased_until timestamptz`, `expires_at timestamptz`;
    - an index on `expires_at`.
  - **Claim**: `INSERT … ON CONFLICT (principal, key) DO UPDATE SET … WHERE <lease expired>
    RETURNING …`. When that returns no row, a `SELECT` reads the current record. All of it runs
    in one transaction.
  - **Migration**: `crates/mbr-idempotency/migrations/0001_mbr_idempotency.sql` exported as
    `MIGRATOR` (`mbr_store_postgres::migrate!()`), with the same rule as `mbr-events-outbox`:
    run it alone, or copy the file into the app's chain. The SQL is idempotent
    (`IF NOT EXISTS`).
  - **The natural-key helper**:
    - `idempotent_insert(table, columns, conflict)` builds
      `INSERT INTO t (cols) VALUES ($1…$n) ON CONFLICT (conflict) DO UPDATE SET <c0> = EXCLUDED.<c0> RETURNING *, (xmax <> 0) AS again`.
      The identifiers are checked against `[a-z_][a-z0-9_]*`.
    - `Created<T> { value: T, again: bool }` implements `FromRow` by reading `again` and
      delegating the rest to `T`.
    - The SQL text is built once (`LazyLock`) at the call site.
- **Rationale**:
  - `xmax <> 0` is offroad's proven trick: it is non-zero exactly when `ON CONFLICT DO UPDATE`
    hit an existing row.
  - A no-op `DO UPDATE` is needed: `DO NOTHING` returns no row.
- **Caveat** (documented): `NULL` values in the conflict columns are never equal, so rows with
  NULLs are never deduplicated. Offroad hit this with a NULL `raw`. Use `NOT NULL` columns, or a
  `NULLS NOT DISTINCT` index (Postgres 15+).
- **Alternatives**: making the generic layer the only mechanism (domain endpoints such as 015
  want `again` in their own body); a query macro (would hide the SQL from `sqlx` offline checks).

## R9. Cross-tab flushing

- **Decision**:
  - `webLock(name)` uses `navigator.locks.request("mbr-offline:" + name, { ifAvailable: true }, fn)`.
    A tab that doesn't get the lock skips this flush; the holder flushes for everyone. Each
    flush reads fresh from IndexedDB, so items queued in another tab are included.
  - Without `navigator.locks`, the outbox runs in single-tab mode (no lock) and logs this once.
  - A `BroadcastChannel("mbr-offline:" + name)` message after each change lets other tabs
    refresh their counts. It is a hint, not a correctness mechanism.
- **Rationale**: Web Locks is in all target browsers (Safari 15.4+). The worst case without it
  is a duplicate send, which the server deduplicates (R7, R8).
- **Alternatives**: a `BroadcastChannel` leader election (more code, and timing-dependent); a
  `localStorage` lease (polling, and clock-dependent).

## R10. Device storage

- **Decision**:
  - `DeviceStore` is a small port with `put`, `get`, `delete`, `list` (ordered by `seq`) and
    `transaction` over the stores `outbox`, `rejected` and `files`.
  - `indexedDbStore(name)` is about 120 lines over raw IndexedDB: each call is a
    promise-wrapped transaction, and there is a version-1 upgrade.
  - `memoryStore()` is for tests and SSR.
  - Files are stored as `Blob`s. IndexedDB keeps `File`/`Blob` natively, and offroad's
    `persist.ts` stores the `File` itself.
  - `QuotaExceededError`, or an `AbortError` whose cause is a quota error, becomes
    `StorageFullError`, which `enqueue` rejects with. It is never swallowed.
  - `usePersistentStorage()` calls `navigator.storage.persist()` and reports `granted`,
    `denied` or `unsupported`.
- **Rationale**: the `idb` package wraps the same small API. A dependency for 120 lines is not
  worth the supply-chain surface.
- **Alternatives**: `idb` or `localforage` (a dependency); `localStorage` (offroad's leads used
  it: 5 MB, synchronous, and no `Blob`s).

## R11. The offline shell

- **Decision**:
  - `offlineShell(options)` is a Vite plugin, active only for `command === "build"`. In
    `generateBundle` it emits `sw.js` from a template string, filled with:
    - `CACHE = "mbr-shell-" + <first 12 hex chars of SHA-256 over the sorted emitted asset names>`;
    - `PRECACHE = ["/", ...entry chunks and CSS]`;
    - `EXCLUDE`: the default `["/api/", "/auth/", "/graphql", "/mcp", "/otel/"]` plus
      `options.exclude`.
  - The worker's behaviour is offroad's `sw.js`, with the exclude list checked first:
    - non-GET, cross-origin and excluded requests are never intercepted;
    - navigations are network-first, with the response stored under `/` and the cached shell
      as the fallback;
    - `/assets/` is cache-first, and only `ok` responses are stored;
    - `activate` deletes every other `mbr-shell-*` cache, then `clients.claim()`.
  - Registration is `registerOfflineShell()` from `@mbround18/offline`, called from the app's
    entry module. 012's CSP check forbids inline scripts.
- **Rationale**: a hash of the asset names changes on every deploy that changes code, which is
  when the cache must change.
- **Alternatives**: Workbox / `vite-plugin-pwa` (large, and its defaults cache more than US3
  allows); a hand-maintained version string (forgotten on deploy).

## R12. The upload queue

- **Decision**: port offroad's `queue.ts` API:
  - `add`, `pause`, `resume`, `hold`, `release`, `recheck`, `retry` (failed items only),
    `clearFinished`, `idle`, `subscribe`;
  - item states `queued | preparing | uploading | storing | done | skipped | failed | held`.

  What changes:
  - Classification, backoff, the limiter, timeouts and CRC come from the `Policy` port (WASM),
    not inline code.
  - Picked files go to the `DeviceStore` before `add` resolves (FR-032). On load, `restore()`
    re-adds them.
  - Each chunk gets an `AbortSignal` with `chunkTimeoutMs` (R4).
  - The queue is file-serial within the `files` limit: smallest file first; parallel chunks
    within a file, gated by the limiter.

  The ported tests are offroad's scenarios, adapted:
  1. 1 in 3 chunk failures, and every file still arrives whole.
  2. Re-picking a file sends only the missing chunks.
  3. `prepare` gets `null` first, then a positive rate.
  4. Hold and release.
  5. `allowed` and `recheck`.
  6. Smallest file first.
  7. A refused 400 fails that file alone, with the server's message.
  8. The limiter goes 4 → 5 on a run of successes, then 5 → 2 after one failure.
  9. The CRC check value: `"123456789"` gives `cbf43926`.

  New scenarios:
  - A timeout while starved doesn't use up tries.
  - Restore after reload.
  - A second-device resume (same scope, name, size and modified time).
- **Alternatives**: rewriting from scratch (loses the tested behaviour from SEMA).

## R13. Browser telemetry (FR-060)

- **Decision**:
  - `createTelemetryBuffer({ transport, max = 500, batch = 20, interval = 10_000 })` keeps log
    records and metric points in a ring.
    - When the ring is full, the oldest entry is dropped and `dropped` is incremented.
    - The `dropped` count is reported as `offline_telemetry_dropped_total` on the next flush.
  - Flushes happen on the interval, on `visibilitychange` to hidden, and on `pagehide`.
  - `otlpTransport({ logs: "/otel/v1/logs", metrics: "/otel/v1/metrics" })` sends OTLP/JSON
    with `sendBeacon`, falling back to `fetch(…, { keepalive: true })`.
  - Attribute values are truncated to 64 characters, and an allow-list of keys removes IDs,
    cookies and IP addresses.
  - The same-origin `/otel/` proxy is the app's job; 004's collector config is the target. The
    guide shows it.
- **Rationale**: this is offroad's telemetry package plus the bound and the drop counter it
  lacked (an offline day would otherwise grow without limit).
- **Alternatives**: the OpenTelemetry JS SDK (about 60 KB; its exporters assume a network and
  have no drop accounting while offline).

## R14. Determinism (SC-006)

- **Decision**:
  - **Rust**: `mbr-offline` functions take `now`, `jitter: f64 ∈ [0, 1)` and samples as
    arguments.
    - `mbr-resumable` takes an `mbr_testkit::Clock` for sweeps.
    - The store retries sleep through `tokio::time::sleep`; tests use
      `#[tokio::test(start_paused = true)]`.
    - `mbr-idempotency` takes a `Clock`.
  - **TS**: every component takes `{ clock, sleep, random }` (`ports.ts`), with real defaults.
    - Tests use a `FakeClock` whose `sleep` resolves when the test advances it.
    - Randomness is mulberry32 with a fixed seed.
    - No `setTimeout` in tests.
- **Alternatives**: vitest fake timers (they patch globals and leak between tests that share
  modules).

## R15. Types in TS

- **Decision**:
  - The `ts` feature exports `SendOutcome`, `Attempt`, `HoldReason`, `LimiterConfig`,
    `ChunkPlan`, `UploadState` and `UploadStatus` with ts-rs, through `mbr-contract-kit`'s
    `export_ts`, into `packages/offline/src/generated/`.
  - The Makefile sets `BINDINGS_CRATES += mbr-offline` and
    `BINDINGS_PATHS += packages/offline/src/generated`, so `bindings-check` covers drift.
  - The WASM `.d.ts` (tsify) types the same shapes. `wasm.ts` asserts at type level that they
    are assignable to the generated ones when the build exists.
- **Rationale**: the TS package must typecheck without wasm-pack (R1), so the types cannot come
  only from the WASM build.

## R16. E2E

- **Decision**:
  - `example-service` gains:
    - `POST /api/notes`: idempotent through the layer with the mem store, and returning
      `again` through `Created`-like logic in memory;
    - `GET /api/notes`;
    - the upload router at `/api/uploads`, with tempdir staging and the `blob` adapter over
      `mbr-blob-fs` in a tempdir.
  - The Playwright `offline` area has three specs:
    - **shell.spec**: load, `context.setOffline(true)`, reload, see the shell and the pending
      count. It also checks that `caches` holds no `/api/` entry, and that a new build is
      picked up on the next online navigation.
    - **outbox.spec**: offline enqueue ×3, reload, back online, three notes on the server.
      Then a route that drops the first response: one note, and the replay is marked `again`.
    - **uploads.spec**: 50 MB of generated bytes in 1 MiB chunks. A `page.route` on
      `**/chunks/*` aborts about 30% of requests, decided by a seeded PRNG in the test. The
      file arrives with a matching CRC. The parallel limit over the last 10 s stays in a band
      of ±1 instead of pinning at the maximum (SC-003).
- **Alternatives**: mock servers in Playwright (they would not exercise the real layer and
  router, and SC-002/003 are about them).
