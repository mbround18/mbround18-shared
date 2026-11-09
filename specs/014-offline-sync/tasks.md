# Tasks: Offline-First Capture and Sync

**Input**: Design documents from `/specs/014-offline-sync/`

**Prerequisites**: plan.md, spec.md, research.md, data-model.md, contracts/, quickstart.md

**Tests**: Requested (Independent Tests per story, SC-001/002/006, constitution TDD rule). Each test task is written first and must fail before the implementation task after it. All tests are deterministic: injected clock/sleep/random/transport (R14), no real timers or network.

**Organization**:
- Phase 2 builds the shared core (`mbr-offline`, the WASM delivery and the TS ports) that both P1 stories need.
- US1 (outbox + idempotency) and US2 (uploads) are both P1 and independent of each other once Phase 2 is done.
- US3–US5 (P2) are independent of each other; US4/US5 hooks read the queues from US1/US2.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: can run in parallel (different files, no dependency on an incomplete task)
- **[Story]**: US1–US5 from spec.md

## Path Conventions

- Crates: `crates/mbr-offline/`, `crates/mbr-idempotency/`, `crates/mbr-resumable/`.
- Package: `packages/offline/` (`@mbround18/offline`); `packages/vite-config/`.
- Reference wiring: `apps/example-service/`, `apps/example-web/`.
- Guide: `docs/guides/offline.md`.

---

## Phase 1: Setup (Shared Infrastructure)

- [X] T001 Add `crc32fast = "1.5"` and dev-only `wasm-bindgen-test = "0.3"` to `[workspace.dependencies]` in `Cargo.toml`. Create `crates/mbr-offline`, `crates/mbr-idempotency` and `crates/mbr-resumable`, each with `Cargo.toml` (workspace package fields, `lints.workspace = true`, minimal default features as in plan.md), `src/lib.rs` with `#![forbid(unsafe_code)]`, `README.md` and a stub `llms.md` with the six section headings (Purpose, When not to use, Features, Environment, Wiring example, Test adapter). `cargo check --workspace` passes.
- [X] T002 [P] Create `packages/offline/` following 012's conventions: `package.json` (`@mbround18/offline`, 0.1.0, `type: module`, Apache-2.0, exports `.`, `./react`, `./telemetry` pointing at `src/*.ts`; scripts `check`, `lint`, `test`; optional peer `react >=19`; dev `fake-indexeddb`, `vitest`, `@testing-library/react`), `tsconfig.json` extending `../../tsconfig.base.json`, `vitest.config.ts` (`passWithNoTests`, `restoreMocks`), `README.md`, stub `llms.md`, `src/index.ts`. Add `packages/offline/wasm/` and `packages/offline/wasm-node/` to `.gitignore`. `pnpm install` and `make web-check` pass.
- [X] T003 [P] `Makefile`: `WASM_CRATES += mbr-offline` with `WASM_FEATURES_mbr-offline := wasm`; `BINDINGS_CRATES := example-contracts mbr-offline` and `BINDINGS_PATHS += packages/offline/src/generated` (set before the `include`); new targets `offline-wasm` (wasm-pack `--target web` into `packages/offline/wasm`, `--out-name mbr_offline`, `--features wasm`; then `--target nodejs` into `packages/offline/wasm-node`) and `offline-wasm-test` (`wasm-pack test --node crates/mbr-offline -- --features wasm`, then `pnpm --filter @mbround18/offline test`); `e2e` depends on `offline-wasm`. Each new target has a `## ` help line.
- [X] T004 [P] `deny.toml`/`cargo deny check`: confirm `crc32fast` (MIT/Apache-2.0) and `wasm-bindgen-test` pass; record the result here as a note.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: the shared policy core, its fixture table, its WASM and TS types, and the TS ports. Blocks US1 and US2.

- [X] T005 Write `crates/mbr-offline/fixtures/policy.json` per `contracts/policy.md`: a `classify` array with at least one case per table row 1–14, plus Retry-After as HTTP-date, invalid Retry-After (ignored, `afterMs` null), `application/vnd.x+json` accepted, `text/html` 200 → `captive-portal`, `expect: "none"` with 204 → done, 409 with `code: "duplicate"` → rejected, 409 with no code → retry, an override turning 404 into hold with its reason propagated; arrays `backoff` (incl. cap and failures > 5), `limiter` (start 4; four successes → 5; one failure → 2; floor at `min`), `timeout` (`rate: null` → 300000; 1 MiB at 3500 B/s → 300000; fast rate clamps to 30000), `crc` (`"123456789"` → `cbf43926`), `uploadId` (fixed vectors computed by the formula in research R6).
- [X] T006 Write `crates/mbr-offline/tests/fixtures.rs` (failing): loads the JSON and runs every array against the Rust API (`Policy::classify`, `Backoff::delay_ms`, `Limiter`, `TimeoutRule`, `crc32_hex`, `upload_id`), reporting the failing case name.
- [X] T007 [P] Write `crates/mbr-offline/tests/{backoff.rs, limiter.rs, chunks.rs, id.rs}` (failing) for the rules in data-model.md: `Backoff` "`delay(failures, jitter) = min(cap, base·2^min(failures, max_exponent)) · (0.5 + jitter)`; `jitter ∈ [0, 1)`"; `LimiterConfig` "`min ≤ start ≤ max`, `min ≥ 1`, else `OfflineError::InvalidConfig`"; `Meter` "`None` with < 2 samples, else `total·1000 / max(1000, now − first)` B/s", window eviction; `ChunkPlan` "`chunks = ⌈size / chunk_size⌉`; `size = 0` → `OfflineError::EmptyFile`; the last chunk may be short", `range(n)`; streaming `Crc32` equals one-shot; `upload_id` is 24 lowercase hex chars and changes with each input.
- [X] T008 Implement `crates/mbr-offline/src/{outcome.rs, policy.rs, backoff.rs, limiter.rs, meter.rs, timeout.rs, chunks.rs, crc.rs, id.rs, error.rs}`: `Attempt`, `Expect`, `SendOutcome` (`#[non_exhaustive]`, serde tag `kind`, camelCase), `HoldReason`, `Override`, `Policy` (+ builder `override_status`), `retry_delay_ms` (max of Retry-After and backoff, ≤ 1 h; IMF-fixdate parsed without a date crate), `Backoff`, `LimiterConfig`, `Limiter`, `Meter`, `TimeoutRule` (+ `starved`), `ChunkPlan`, `Crc32`/`crc32_hex` (crc32fast), `upload_id` (sha2), `OfflineError` (`InvalidConfig`, `EmptyFile`, `InvalidRetryAfter`). T006 and T007 pass; `cargo clippy -p mbr-offline --all-targets -- -D warnings` clean.
- [X] T009 Implement `crates/mbr-offline/src/wasm.rs` (feature `wasm`): wasm-bindgen exports named in `contracts/policy.md` (`classify`, `retryDelayMs`, `backoffMs`, `chunkTimeoutMs`, `starved`, `chunkPlan`, `crc32`, classes `Crc32`, `Limiter`, `Meter`, `uploadId`), serialising through `mbr_contract_kit::json_serializer()`; on wasm32 enable `getrandom/wasm_js` only if pulled in. `make wasm-check` passes.
- [X] T010 Write `crates/mbr-offline/tests/wasm.rs` (`wasm_bindgen_test`, `#![cfg(target_arch = "wasm32")]`) running the same `policy.json` (`include_str!`) through the exported functions. `make offline-wasm-test` passes the Rust half.
- [X] T011 [P] Implement `crates/mbr-offline/src/ts.rs` (feature `ts`): an `export_bindings` test calling `mbr_contract_kit::export_ts` for `SendOutcome`, `Attempt`, `HoldReason`, `LimiterConfig`, `ChunkPlan`, `UploadState`, `UploadStatus` (the latter two defined here as the wire types `mbr-resumable` reuses) into `packages/offline/src/generated/`. Run `make bindings`, commit the generated files; `make bindings-check` is clean.
- [X] T012 [P] Write `packages/offline/src/ports.ts` (`Ports`: `clock.now()`, `sleep(ms, signal?)`, `random()`, real defaults) and `packages/offline/src/testing.ts` (`FakeClock` whose `sleep` resolves only on `advance(ms)`, `mulberry32(seed)`), with `src/ports.test.ts` covering advance ordering and abort.
- [X] T013 Write `packages/offline/src/policy.ts` (the `Policy` port interface, data-model.md) and `src/wasm.ts` (`wasmPolicy(loader?)` via `createLazyWasm(() => import("@mbround18/offline-wasm"))`, `ready` promise, adapters from the WASM classes to the port) plus `src/wasm-stub.ts` (same exports; `init` rejects with `Error("mbr-offline WASM not built: run make offline-wasm")`). Add `src/policy.fixtures.test.ts`: imports `crates/mbr-offline/fixtures/policy.json`, runs every case against `packages/offline/wasm-node` with `describe.skipIf(!built)` and a skip message naming `make offline-wasm`. `make offline-wasm-test` runs it unskipped and green (SC-001).
- [X] T014 [P] Write `packages/offline/src/device-store.test.ts` (failing) as a shared conformance suite run against `memoryStore()` and `indexedDbStore(name)` (with `fake-indexeddb`): put/get/delete/list ordered by `seq` for stores `outbox`, `rejected`, `files`; Blob round-trip; a quota failure (stubbed `QuotaExceededError`) rejects with `StorageFullError`, never resolves silently.
- [X] T015 Implement `packages/offline/src/{device-store.ts, memory-store.ts, idb.ts}`: the `DeviceStore` port, `StorageFullError`, `memoryStore()`, and `indexedDbStore(name)` (database `mbr-offline:<name>`, version 1 upgrade creating `outbox` keyPath `id` with index `seq`, `rejected` keyPath `id`, `files` keyPath `deviceKey`; one promise-wrapped transaction per call). T014 passes.
- [X] T016 [P] Write `packages/offline/src/lock.test.ts` then implement `src/lock.ts`: `webLock(name)` using `navigator.locks.request("mbr-offline:" + name, { ifAvailable: true }, fn)` returning `undefined` when not acquired; `noLock()`; when `navigator.locks` is absent `webLock` degrades to single-tab mode and logs once (R9).

**Checkpoint**: `cargo test -p mbr-offline`, `make wasm-check`, `make offline-wasm-test`, `pnpm --filter @mbround18/offline test` all pass.

---

## Phase 3: User Story 1 - Small mutations never block and never duplicate (Priority: P1) 🎯 MVP

**Goal**: an outbox call persists locally, flushes under the shared policy, and the server applies it exactly once.

**Independent Test**: a scripted transport returns network error, 503, 409, 429 + Retry-After, 422, then 201; check kept/dropped/reported items. Replay the same item against the Postgres-backed endpoint: one row, `again: true`.

### Tests for User Story 1

- [X] T017 [P] [US1] Write `crates/mbr-idempotency/tests/layer.rs` (failing) with `tower::ServiceExt::oneshot` and `MemIdempotencyStore`, one test per row of `contracts/idempotency.md`'s behaviour table: safe methods pass through; missing key with `require(false)` passes, with `require(true)` → 400 `idempotency-key-required`; key "1–255 bytes, visible ASCII (`0x21..=0x7E`)" else 400 `idempotency-key-invalid`; body > `max_body` → 413; replay returns stored status, only `content-type`/`location`/`etag` headers, body, and `Idempotent-Replayed: true` while the handler runs once; in-flight → 409 `idempotency-in-progress` with `Retry-After: 1`; expired lease is reclaimed (FakeClock); different body same key → 422 `idempotency-key-reused`; 5xx, 401, 403, 408, 409, 425, 429 and handler errors are released (handler runs again); records expire after TTL and `sweep` removes them; two principals with the same key do not collide (feature `auth`).
- [X] T018 [P] [US1] Write `packages/offline/src/outbox.test.ts` (failing) with `memoryStore()`, a scripted fake `Policy`/sender, `FakeClock` and `noLock()`: enqueue persists before resolving (store has it when the promise resolves) and never awaits `policy.ready`; flush triggers (start, `online`, `visibilitychange` → visible, enqueue, interval 20 s); scripted sequence network error → 503 → 409 in-progress → 429 Retry-After 7 → 422 → 201 leaves the right items kept, held, rejected (with server reason) and done; FIFO per `key` (a retrying item blocks only its own key); `Idempotency-Key` header equals `idempotencyKey` (default the UUID v7 `id`); stale contract hash → `Hold(StaleContract)`; `release()` re-evaluates held items; `dismiss(id)`; `clear()` without `confirm` throws `UnsentItemsError` with the count; policy unavailable → stats report `policy: "unavailable"` and nothing is sent or lost.
- [X] T019 [P] [US1] Write `packages/offline/src/outbox.sim.test.ts` (failing): 1,000 seeded (mulberry32) runs of random offline/online, reload (recreate the outbox over the same store), duplicate send and lost response against an in-memory server that dedups by `Idempotency-Key`; assert zero lost items and zero duplicate effects (SC-002, outbox half).

### Implementation for User Story 1

- [X] T020 [US1] Implement `crates/mbr-idempotency/src/{key.rs, fingerprint.rs, record.rs, store.rs, mem.rs, error.rs}`: `IdempotencyKey` ("1–255 bytes, visible ASCII (`0x21..=0x7E`)"), `RecordKey`, `Fingerprint` ("SHA-256 of `method \n path?query \n body`"), `StoredResponse` (allow-list `content-type`, `location`, `etag`), `Record`, `Claim`, the RPITIT `IdempotencyStore` port (`claim`, `complete`, `release`, `sweep`), `MemIdempotencyStore` (mutex map), `IdempotencyError` (`#[non_exhaustive]`: `InvalidKey`, `BodyTooLarge`, `Store(String)`, `Database` under `postgres`), and `pub mod codes` with the problem-code constants.
- [X] T021 [US1] Implement `crates/mbr-idempotency/src/{layer.rs, metrics.rs}`: `IdempotencyLayer` builder (`new(store)`, `.ttl(24 h)`, `.lease(60 s)`, `.max_body(1 MiB)`, `.require(false)`, `.clock(..)`, `#[must_use]`), the service following `mbr-server-layers/src/origin.rs` (Arc config, `BoxFuture`, `take_ready`, `ApiError.into_response()` for problems), principal from `mbr_auth_axum::CurrentPrincipal` under feature `auth` else `"anonymous"`, span `idempotency.claim` with `outcome`, counter `idempotent_replay_total`; store unavailable → 503 `idempotency-store-unavailable`. T017 passes.
- [X] T022 [US1] Write `crates/mbr-idempotency/migrations/0001_mbr_idempotency.sql` (idempotent `CREATE TABLE IF NOT EXISTS mbr_idempotency` with columns from research R8, primary key `(principal, key)`, index on `expires_at`) and `src/pg.rs` (feature `postgres`): `MIGRATOR = mbr_store_postgres::migrate!()` documented like `mbr-events-outbox`, `PgIdempotencyStore::new(pool)` with the single-transaction claim (`INSERT … ON CONFLICT … DO UPDATE … WHERE lease expired RETURNING`, then `SELECT` when no row). Add `deps-check` confirmation that `mbr-idempotency --no-default-features` pulls no sqlx.
- [X] T023 [US1] Implement `crates/mbr-idempotency/src/create.rs` (feature `postgres`): `idempotent_insert(table, columns, conflict) -> Result<String, IdempotencyError>` producing exactly the SQL in `contracts/idempotency.md`, identifiers matching "`^[a-z_][a-z0-9_]{0,62}$`", `conflict` non-empty and ⊆ `columns`; `Created<T> { value, again }` with `FromRow`. Unit-test the SQL text and identifier rejection.
- [X] T024 [US1] Write `crates/mbr-idempotency/tests/{pg.rs, create.rs}` (`#[ignore]`, feature `integration`, testcontainers Postgres labelled `org.mbround18.shared=test`): the T017 store-level cases against `PgIdempotencyStore`; concurrent claims on one key yield exactly one `Fresh`; `idempotent_insert` returns `again: false` then `true` for the same natural key, and the NULL caveat test documents that NULL conflict columns are not deduplicated. Add the crate to `make integration`.
- [X] T025 [US1] Implement `packages/offline/src/{transport.ts, outbox.ts}`: `httpSender({ url, method, expect, headers })` (`credentials: "same-origin"`, `redirect: "manual"`, 012 `x-requested-with` marker, reads `content-type`, `retry-after`, problem `code`; aborts → `timedOut`) and `createOutbox` per `contracts/offline-ts.md` (`enqueue`, `flush` under `lock` awaiting `policy.ready`, triggers, per-key FIFO, `stats`, `subscribe`, `rejected`, `dismiss`, `release`, `clear({ confirm })`, `stop`, `BroadcastChannel` refresh hint); `OutboxItem` per data-model.md ("`id` = UUID v7 (client); `seq` monotonic per outbox; `idempotencyKey` = caller-derived or `id`"). T018 and T019 pass.
- [X] T026 [US1] Wire `apps/example-service/src/notes.rs`: `POST /api/notes` (body `{ text }`, 1–500 chars, returns `201 { id, text, again: false }`) and `GET /api/notes`, behind `IdempotencyLayer::new(MemIdempotencyStore::default())` inside the auth layer; mount in `lib.rs`. Add a Rust test that a repeated key returns the stored 201 with `Idempotent-Replayed: true` and one note exists.
- [X] T027 [US1] Add `apps/example-web/src/pages/Offline.tsx` (route `/offline`, linked from the nav): a notes form calling `outbox.enqueue`, "N waiting to send", the rejected list with reasons and dismiss; lazy-loaded with `React.lazy`. Alias `@mbround18/offline-wasm` in `apps/example-web/vite.config.ts` with `viteWasmAlias(..., "../../packages/offline/wasm", "../../packages/offline/src/wasm-stub.ts")`.
- [X] T028 [US1] Add the `offline` feature area to `apps/example-web/playwright.config.ts` and write `apps/example-web/tests/e2e/offline/outbox.spec.ts`: set offline, enqueue three notes, reload, set online → three notes on the server; then route `**/api/notes` to drop the first response after forwarding it → one note, and the retried send is replayed (`Idempotent-Replayed: true`).

**Checkpoint**: `cargo test -p mbr-idempotency`, `pnpm --filter @mbround18/offline test`, `make integration` (Postgres half), and `playwright test --project offline` (outbox.spec) pass.

---

## Phase 4: User Story 2 - Large files resume across reloads and devices (Priority: P1)

**Goal**: offroad's upload protocol on both sides, resuming across reload and device, with AIMD parallelism and the throughput floor.

**Independent Test**: the ported offroad scenarios plus random chunk failure, kill-and-restore, and a second-device resume; every byte arrives exactly once with a matching CRC.

### Tests for User Story 2

- [X] T029 [P] [US2] Write `crates/mbr-resumable/tests/start.rs` (failing, `tempfile` staging, `MemStore`): `StartRequest` validation — `name` "1–255 bytes, no `/`, `\`, NUL or control chars, not `.`/`..`", `scope` "1–200 bytes of `[A-Za-z0-9._/-]`, no `..` segment", "`size > 0` and `≤ max_size` (default 20 GiB)" → 400 otherwise; the id equals `mbr_offline::upload_id("{scope}/{name}", size, modified, chunk_size)`; a second `start` returns the same upload; an upload begun at another allowed chunk size is resumed at its own size; store already has the key at the same size → `Done`, `skipped: true`, nothing staged; at a different size → `stored_key` `name-2.ext`, `-3`, … up to 999 then 400.
- [X] T030 [P] [US2] Write `crates/mbr-resumable/tests/chunks.rs` and `tests/complete.rs` (failing): `put_chunk` rejects `n ≥ chunks`, wrong length, CRC mismatch; a duplicate chunk is a no-op; chunks are accepted in `Receiving` and `Failed`, no-op in `Storing`/`Done`; `status.received` is sorted; `complete` with missing chunks → 400 listing up to 20; full set → `Storing` then `Done` with only `manifest.json` left; `MemStore` failing 4 times then succeeding → `Done`; failing 5 times → `Failed` with `error`, `data` deleted, parts kept, a second `complete` retries. Store backoff 2/4/8/16 s is asserted with `#[tokio::test(start_paused = true)]`.
- [X] T031 [P] [US2] Write `crates/mbr-resumable/tests/{sweep.rs, simulation.rs}` (failing): `sweep(now)` removes uploads older than `sweep_after` (FakeClock) and skips `Storing`; the simulation runs 1,000 seeded (`rand_chacha`) sequences of shuffled, duplicated and dropped chunks, restarts (new `Uploads` over the same staging dir) and repeated `start`/`complete`, asserting each file is stored once with the original bytes (SC-002, upload half).
- [X] T032 [P] [US2] Write `crates/mbr-resumable/tests/router.rs` (failing, feature `axum`): each endpoint in `contracts/resumable-http.md` with its status codes and problem bodies, `x-crc32` missing/invalid → 400, body over `chunk_size + 64 KiB` → 413, `authorize` returning an error → 403, `UploadStatus` JSON shape (camelCase, `received` sorted).
- [X] T033 [P] [US2] Write `packages/offline/src/uploads.test.ts` (failing) with a fake `UploadTransport` backed by an in-memory server, `memoryStore()`, `FakeClock` and the scripted `Policy` wired to the real limiter semantics: the nine offroad scenarios listed in research R12 (1-in-3 chunk failures still deliver whole files; re-pick sends only missing chunks; `prepare` gets `null` then a positive rate; hold/release; `allowed` + `recheck`; smallest first; refused 400 fails that file alone with the server message; limiter 4 → 5 → 2; CRC check value) plus: a timeout while starved does not use up tries and starts no new file; `restore()` after a simulated reload re-adds stored files and resumes; a second-device resume (fresh store, same scope/name/size/modified) sends only missing chunks; the device copy is deleted on `done` and `skipped`; `files` copied to the store before `add` resolves.

### Implementation for User Story 2

- [X] T034 [US2] Implement `crates/mbr-resumable/src/{manifest.rs, staging.rs, store.rs, mem.rs, error.rs}`: `Manifest` (atomic `manifest.json.tmp` → rename), `UploadState`/`UploadStatus` (reuse `mbr-offline`'s wire types), chunk files (`<n>.part.tmp`, `sync_data`, rename), the RPITIT `Store` port (`size`, `put_file`), `MemStore` (feature `mem`, failure injection), `ResumableError` (`#[non_exhaustive]`: `BadRequest`, `NotFound`, `Store`, `Io`).
- [X] T035 [US2] Implement `crates/mbr-resumable/src/{uploads.rs, sweep.rs}`: `Uploads` builder (`new(staging_root, store)`, `.chunk_size(1 MiB)` clamped 1–64 MiB, `.max_size`, `.store_attempts(5)`, `.store_backoff(2 s)` doubling, `.sweep_after(14 d)`, `.clock`), `start`/`put_chunk`/`status`/`complete` (spawned join + store task) with a `tokio::sync::Mutex` serialising manifest changes, `sweep` and `sweep_every`; spans `resumable.start|chunk|complete|store` with `outcome`; `upload_bytes_total`. T029–T031 pass.
- [X] T036 [P] [US2] Implement `crates/mbr-resumable/src/blob.rs` (feature `blob`): `BlobStoreSink<B: mbr_blob_core::BlobStore>` (`size` via `head`, `put_file` streaming the file as `Body::Stream` with `size_hint`), with a test against `MemoryBlobStore`.
- [X] T037 [US2] Implement `crates/mbr-resumable/src/router.rs` (feature `axum`): `router(uploads)` and `RouterOptions::authorize`, body limit `chunk_size + 64 KiB`, error mapping 400/404/502/500 as `application/problem+json`. T032 passes.
- [X] T038 [US2] Implement `packages/offline/src/{limiter.ts, uploads.ts}`: `httpUploadTransport(base)` and `createUploadQueue` per `contracts/offline-ts.md` (methods `add`, `restore`, `pause`, `resume`, `hold`, `release`, `recheck`, `retry`, `clearFinished`, `idle`, `subscribe`, `stats`; `UploadItem.state` "`queued \| preparing \| uploading \| storing \| done \| skipped \| failed \| held`"), using the `Policy` port for classify, backoff, limiter, meter, `chunkTimeoutMs`/`starved` and CRC; `StoredFile.deviceKey` "`{scope}/{name}\|{size}\|{lastModified}`"; tries start 3, chunk 5, complete/status 3 for non-network retries; poll 1500 ms while `storing`. T033 passes.
- [X] T039 [US2] Wire `apps/example-service/src/uploads.rs`: `Uploads` with tempdir staging and `BlobStoreSink` over `mbr-blob-fs` in a tempdir (paths from settings, defaults under the OS temp dir), mounted at `/api/uploads`, sweep hourly.
- [X] T040 [US2] Add an upload section to `apps/example-web/src/pages/Offline.tsx` (file picker → `uploads.add`, per-item state and progress, `restore()` on mount) and write `apps/example-web/tests/e2e/offline/uploads.spec.ts`: 50 MB of generated bytes in 1 MiB chunks; `page.route("**/api/uploads/*/chunks/*")` aborts ~30% of requests chosen by a seeded PRNG; the file is `done` with a server-side CRC match; the exposed `parallel` stat over the last 10 s stays within ±1 (SC-003).

**Checkpoint**: `cargo test -p mbr-resumable --all-features`, `pnpm --filter @mbround18/offline test`, `playwright test --project offline` (uploads.spec) pass.

---

## Phase 5: User Story 3 - The app opens with no network (Priority: P2)

**Goal**: an opt-in service worker serving the shell offline, never caching API or authenticated responses.

**Independent Test**: Playwright offline reload shows the shell with the queue count; a new build is picked up on the next online navigation; no `/api/` entry in `caches`.

- [X] T041 [P] [US3] Write `packages/vite-config/src/offline-shell.test.ts` (failing): run the emitted `sw.js` against a fake `self`/`caches`/`fetch` and assert each rule in `contracts/offline-shell.md` in order — install precaches and `skipWaiting`; activate deletes other `mbr-shell-*` caches only and claims; non-GET, cross-origin, `Authorization`-bearing and excluded paths (`/api/`, `/auth/`, `/graphql`, `/mcp`, `/otel/` plus options) are not intercepted and never reach `cache.put` (FR-071); navigations network-first, stored under `/`, cached `/` on failure; `/assets/` cache-first storing only `ok` non-opaque; other paths network-only; `CACHE` changes when the emitted file names change; plugin is inert for `serve`.
- [X] T042 [US3] Implement `packages/vite-config/src/{sw-template.ts, offline-shell.ts}` and export `offlineShell` from `src/index.ts`: `generateBundle` emits `fileName` (default `sw.js`) with `CACHE = "mbr-shell-" + sha256(sorted emitted names).slice(0, 12)`, `PRECACHE = ["/", entry chunks, CSS, ...precache]`, `EXCLUDE`. T041 passes.
- [X] T043 [P] [US3] Write `packages/offline/src/register.test.ts` then implement `src/register.ts`: `registerOfflineShell(url = "/sw.js", { dev = false })` registers only when `serviceWorker` exists and, unless `dev`, not on a Vite dev server; returns the registration or `undefined`.
- [X] T044 [US3] Enable in the reference app: `offlineShell()` in `apps/example-web/vite.config.ts`, `registerOfflineShell()` in `apps/example-web/src/main.tsx` (module script; CSP check still passes); write `apps/example-web/tests/e2e/offline/shell.spec.ts`: load, wait for the controller, `context.setOffline(true)`, reload → Offline page with "N waiting to send" in < 1 s (SC-004); `caches` keys contain no `/api/`, `/auth/` or `/graphql` URL; back online, a changed `sw.js` is installed and used on the next navigation.

**Checkpoint**: `pnpm --filter @mbround18/vite-config test` and `playwright test --project offline` (shell.spec) pass.

---

## Phase 6: User Story 4 - The device keeps what it promised (Priority: P2)

**Goal**: persistent storage requested and reported, wake lock while sending, leave warning while pending.

**Independent Test**: hook tests with stubbed `navigator.storage`, `navigator.wakeLock` and `beforeunload`, plus the Offline page showing the persistence state.

- [X] T045 [P] [US4] Write `packages/offline/src/react/device.test.tsx` (failing, `@testing-library/react`): `usePersistentStorage()` → `"pending"` then `"granted" | "denied" | "unsupported"`; `useWakeLock(on)` acquires when `on`, releases when off or unmounted, re-acquires on `visibilitychange` → visible, no-op without `navigator.wakeLock`; `useLeaveWarning(on)` adds a `beforeunload` handler calling `preventDefault` only while `on`.
- [X] T046 [US4] Implement `packages/offline/src/react/{usePersistentStorage.ts, useWakeLock.ts, useLeaveWarning.ts, index.ts}`. T045 passes.
- [X] T047 [US4] Use them in `apps/example-web/src/pages/Offline.tsx`: show the persistence state (and a notice when denied), hold the wake lock while either queue is sending, warn on leave while anything is pending.

**Checkpoint**: `pnpm --filter @mbround18/offline test` passes.

---

## Phase 7: User Story 5 - People and operators can see the queue (Priority: P2)

**Goal**: live queue stats in the UI and bounded, batched OTLP telemetry.

**Independent Test**: `useQueue` reports pending/oldest/rate with a FakeClock; the telemetry buffer drops oldest first and counts drops; reconnect flushes in batches.

- [X] T048 [P] [US5] Write `packages/offline/src/react/queue.test.tsx` (failing): `useQueue(queue)` returns `QueueStats` (`pending`, `held`, `rejected`, `oldestAgeMs`, `sending`, `rateBps`, `parallel`) updating on `subscribe`, rate sampled every 1 s over 8 s from the injected clock; `useOnline()` follows `online`/`offline` events and is set online by a successful send.
- [X] T049 [US5] Implement `packages/offline/src/react/{useQueue.ts, useOnline.ts}` and export from `react/index.ts`. T048 passes.
- [X] T050 [P] [US5] Write `packages/offline/src/telemetry/buffer.test.ts` (failing): ring `max = 500`, overflow drops oldest and increments `dropped`, reported as `offline_telemetry_dropped_total` on the next flush; flush in batches of 20 on interval (FakeClock), on `visibilitychange` → hidden and `pagehide`; transport failure keeps entries; attribute keys outside the allow-list are removed and values truncated to 64 chars; the OTLP/JSON body shape for logs (`resourceLogs`) and metrics (`resourceMetrics`); `sendBeacon` with `fetch(keepalive)` fallback.
- [X] T051 [US5] Implement `packages/offline/src/telemetry/{buffer.ts, otlp.ts, index.ts}`: `createTelemetryBuffer`, `otlpTransport({ logs, metrics })`, `instrumentQueue(buffer, queue, name)` recording `offline_queue_depth{queue}`, `offline_queue_oldest_seconds{queue}`, `offline_send_total{queue,outcome}`, `upload_parallel_limit`, `upload_bytes_total`. T050 passes.
- [X] T052 [US5] Show "N waiting to send", oldest age and live rate in `apps/example-web/src/pages/Offline.tsx` via `useQueue`, and instrument both queues with the telemetry buffer posting to `/otel/v1/*` (the example service answers 204 to `/otel/v1/logs` and `/otel/v1/metrics`; a real proxy is described in the guide).

**Checkpoint**: `pnpm --filter @mbround18/offline test` passes; the Offline page shows live stats.

---

## Phase 8: Polish & Cross-Cutting Concerns

- [X] T053 [P] Write the full `llms.md` for `crates/mbr-offline`, `crates/mbr-idempotency`, `crates/mbr-resumable` and `packages/offline` (six sections, in order), and README doctests for each crate's wiring example; `make llms` and `make llms-check` pass.
- [X] T054 [P] Write `docs/guides/offline.md`: the five design rules, adding an outbox (one import, one layer, one `enqueue`), uploads, the offline shell, the device-data-is-unencrypted statement and sign-out warning (FR-070), building the WASM (`make offline-wasm`), the `/otel/` proxy, and the `NULL` conflict-column caveat.
- [X] T055 [P] CI: in `.github/workflows/ci.yml` and `templates/ci.yml` (kept identical by `make templates-check`), add `offline-wasm-test` to the `bindings + wasm` job (wasm-pack via pinned `taiki-e/install-action`) and install wasm-pack in the `e2e` job; `make templates-check` passes.
- [X] T056 [P] `CHANGELOG.md` (Added: 014 crates, package, `offlineShell`, Make targets) and `CONTRIBUTING.md` (crate/package table rows, `make offline-wasm`).
- [X] T057 Run the quickstart (`specs/014-offline-sync/quickstart.md`) end to end and fix anything it finds; then the batch-end gate `make check web-check e2e`. Record what ran and anything deferred here.

---

## Dependencies & Execution Order

- **Setup (T001–T004)** → **Foundational (T005–T016)** → user stories.
- **US1 (T017–T028)** and **US2 (T029–T040)** depend only on Phase 2; they can run in parallel.
- **US3 (T041–T044)** depends only on Phase 1 for the plugin; T044 needs T027 (the Offline page).
- **US4 (T045–T047)** and **US5 (T048–T052)** depend on Phase 2; T047/T052 need the Offline page (T027) and, for upload stats, T038.
- **Polish (T053–T057)** after all stories.

Within a story: tests first (must fail) → crate/core → adapters → wiring → e2e.

## Parallel Examples

- **Phase 2**: T007, T011, T012, T014, T016 together once T005 exists.
- **US1**: T017, T018, T019 together; then T020→T021 (Rust) alongside T025 (TS).
- **US2**: T029–T033 together; then T034→T035→T037 (Rust) alongside T038 (TS), with T036 any time after T034.
- **P2 stories**: T041, T045, T048, T050 together.

## Implementation Strategy

1. **MVP** = Phases 1–3: shared policy + outbox + idempotency layer, demonstrated by the notes page and `outbox.spec`. This is what 015-encounter-capture needs first.
2. Add US2 (uploads), then US3 (shell), US4, US5 — each ends at a checkpoint and a commit.
3. Minimum viable verification per task (crate/package tests touched); the full `make check web-check e2e` runs once in T057.

## Implementation Notes

- **US2 deviations (mbr-resumable):**
  - `authorize` runs on all four endpoints, not only `POST /`; for the other three, the scope comes from the stored manifest.
  - The 413 body limit is the upload's own `chunk_size` + 64 KiB, so an upload begun at a larger chunk size still resumes against a server configured smaller.
  - Temp chunk files are `<n>.part.tmp.<seq>`, so concurrent writers of one chunk don't overwrite each other.
  - Scopes with empty segments are refused, matching `BlobKey`.
  - Sweep age is measured from the manifest's `created_ms`, which keeps it deterministic under `FakeClock`.
  - `complete` re-runs the store for a `storing` manifest with no task running (after a restart).
  - `upload_bytes_total` uses `mbr-metrics-text`.
- **T039:** `POST` goes to the mount path itself (`/api/uploads`, no trailing slash): axum serves a nested `/` there, and `httpUploadTransport` was changed to match.
  - Chunk `PUT`s are `application/octet-stream`, which the default origin gate refuses (415). `uploads::origin_policy()` relaxes only the JSON rule, only for chunk routes, and keeps the origin checks.
  - `GET /api/uploads-crc32?key=` serves the e2e server-side CRC check.
  - `--uploads-dir`/`UPLOADS_DIR` defaults to the OS temp directory; e2e uses `apps/example-web/.e2e-uploads`, cleared at the start of each run.
- **T040:** a local 50 MB upload takes ~15 s, so "the last 10 s" would include the start-up ramp. `uploads.spec` instead checks the second half of the run: at least 90% of samples within ±1 of the median, none at the ceiling. 10/10 passed under `--repeat-each 10`.
  - **T057:** Ran quickstart §1–§5 through the batch-end gate: `make check` (fmt, clippy, tests, deny, llms, templates, deps, bindings, wasm-check), `make offline-wasm-test`, `make web-check` (`@mbround18/offline` 133 tests), `make e2e` (13 passed, offline area included) and `make integration` (Postgres idempotency conformance). The gate found unformatted mbr-offline sources and clippy lints that only fire under `--all-targets --all-features` (a long first doc paragraph in `uploads.rs`, `run` at 102 lines, `semicolon_if_nothing_returned` in tests); fixed with `cargo fmt`, `cargo clippy --fix` and a `log_pod_identity` helper. Nothing deferred.
