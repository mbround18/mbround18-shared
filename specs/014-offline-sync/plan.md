# Implementation Plan: Offline-First Capture and Sync

**Branch**: `014-offline-sync` | **Date**: 2026-11-07 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `/specs/014-offline-sync/spec.md`, with the four
decisions recorded at its end. Reference implementation: `~/development/offroad` (read-only).

## Summary

Three Rust crates and one TypeScript package, plus an opt-in service worker in the 012 Vite preset:

1. **`crates/mbr-offline`** is the one implementation of the rules every queue shares. It has
   no IO and no async, and it builds for wasm32.
   - The response policy (FR-010) and backoff (FR-011).
   - The AIMD `Limiter`, the rate `Meter` and the chunk-timeout rule with its throughput floor.
   - The chunk plan, CRC-32 and upload-id derivation.
   - `fixtures/policy.json`: the shared fixture table (SC-001).
   - The `wasm` feature exports all of it through wasm-bindgen; the `ts` feature exports the
     types through ts-rs.
2. **`crates/mbr-idempotency`** provides the `Idempotency-Key` Tower layer (FR-040).
   - The `IdempotencyStore` port, with a mem adapter.
   - The `postgres` feature adds a `PgIdempotencyStore` and the `idempotent_insert` /
     `Created<T>` helper for natural keys (FR-041).
3. **`crates/mbr-resumable`** is the server side of offroad's upload protocol (FR-031).
   - `start` / `put_chunk` / `status` / `complete`, with disk staging and sweeping.
   - A `Store` port; the `blob` feature adapts 007's `BlobStore`, and `mem` is for tests.
   - The `axum` feature adds a router.
4. **`packages/offline`** (`@mbround18/offline`) is the browser side.
   - The outbox and the upload queue (a port of offroad's queue onto the shared policy).
   - The `DeviceStore` port, with IndexedDB and memory adapters.
   - A cross-tab lock, the WASM policy loader, React hooks (`/react`) and the buffered OTLP
     telemetry (`/telemetry`).
5. **`packages/vite-config`** gains `offlineShell()`, which emits a versioned `sw.js` at build
   time. `@mbround18/offline` gains `registerOfflineShell()`.

`apps/example-service` mounts an idempotent `/api/notes` and the upload router.
`apps/example-web` gains an Offline page and an `offline` Playwright area. Together they are
SC-005's reference wiring.

## Technical Context

**Language/Version**:
- Rust 1.99.1, edition 2024 (workspace pin).
- TypeScript ~6.0.3, Node ≥ 24, pnpm 12.4.2.

**Primary Dependencies**:
- **mbr-offline**:
  - `serde`, `thiserror`, `sha2`, and `crc32fast` 1.5 (**new workspace dependency**; pure
    Rust, builds for wasm32).
  - Feature `wasm`: `wasm-bindgen`, `tsify`, `serde-wasm-bindgen`, following
    `mbr-contract-kit`'s `wasm` feature.
  - Feature `ts`: `ts-rs` through `mbr-contract-kit/ts`.
  - Dev: `wasm-bindgen-test` (**new**, run only by `make offline-wasm-test`).
- **mbr-idempotency**:
  - `tower` 0.5, `axum` 0.8 (no defaults), `http`, `bytes`, `http-body-util`, `sha2`, `serde`,
    `thiserror`, `tracing`.
  - `mbr-errors` (`axum`) and `mbr-testkit` (`Clock`).
  - Feature `postgres`: `mbr-store-postgres` (sqlx 0.9).
  - Feature `auth`: `mbr-auth-axum`, which keys records by `CurrentPrincipal`.
- **mbr-resumable**:
  - `tokio` (`fs`, `sync`, `time`), `serde`, `serde_json`, `thiserror`, `tracing`, `bytes`.
  - `mbr-offline` (id derivation, CRC) and `mbr-testkit` (`Clock`).
  - Feature `blob`: `mbr-blob-core`.
  - Feature `axum`: `axum`, `mbr-errors`.
- **@mbround18/offline**:
  - No runtime dependencies. The IndexedDB wrapper is hand-written (about 120 lines).
  - Optional peer dependency `react` ≥ 19 for `/react`.
  - Dev: vitest, `fake-indexeddb` (**new dev dependency**), `@testing-library/react` (already
    used by 012).

**Storage**:
- **Browser**: IndexedDB database `mbr-offline:<name>` with three stores:
  - `outbox`: keyed by item id, indexed by `seq`;
  - `rejected`;
  - `files`: the picked files' bytes, until the server says `done`.
- **Server**:
  - Upload staging on local disk: `<root>/<id>/{manifest.json, <n>.part, data}`.
  - Finished files go through the `Store` port.
  - Idempotency records go to Postgres (`mbr_idempotency` table) or memory.

**Testing**:
- **Rust**:
  - Unit and contract tests per crate.
  - `mbr-offline` runs the fixture table natively. `make offline-wasm-test`
    (`wasm-pack test --node`) runs the same table through the wasm32 build.
  - `mbr-resumable` uses `tempfile` staging, the mem `Store` and paused tokio time for the
    store retries.
  - `mbr-idempotency`:
    - the layer is tested against the mem store through `tower::ServiceExt::oneshot`;
    - the Postgres adapter runs `#[ignore]` conformance tests behind `integration`
      (testcontainers, labelled `org.mbround18.shared=test`).
  - SC-002's randomised sequences run in a seeded ChaCha simulation (`rand_chacha`, already a
    workspace dependency). No proptest.
- **TypeScript**:
  - Vitest with injected `Clock`, `Sleep`, `Random` and transport, `fake-indexeddb` for the
    IndexedDB adapter, and a seeded mulberry32 for the outbox simulation.
  - The offroad `queue.test.ts` scenarios are ported (R12).
  - The fixture table runs against the Node build of the WASM when it is present (R2).
- **E2E**: Playwright area `offline` in `apps/example-web`, covering:
  - offline reload;
  - outbox replay;
  - lossy-link upload (SC-003);
  - the service-worker exclude list.

**Target Platform**:
- Evergreen browsers, including iOS Safari ≥ 16.4: Web Locks, Wake Lock where supported,
  IndexedDB and service workers.
- Linux servers.
- Native and Tauri adapters are out of scope; the ports leave room for them.

**Project Type**: three library crates and one pnpm package in the existing workspace,
extensions to `vite-config`, `example-service` and `example-web`.

**Performance Goals**:
- `enqueue` resolves after a single IndexedDB transaction (< 20 ms typical) and never waits
  on WASM init.
- The policy calls are pure and allocation-light.
- WASM is lazy-loaded on first flush and is under 60 KB gzipped (`wasm-release` profile).
- The offline shell opens in under 1 s (SC-004).

**Constraints**:
- No network in `cargo test` or vitest.
- No real timers in tests (SC-006).
- The service worker never caches `/api/`, `/auth/`, `/graphql` or `/mcp`.
- Device data is not encrypted (spec decision 3, documented in the guide).
- The `/api/` paths stay same-origin, so cookies and the 012 transport rules apply unchanged.

**Scale/Scope**:
- 3 crates (about 2.5k LOC) and 1 package (about 2k LOC TS).
- About 90 tasks across 5 stories.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Status | Notes |
|---|---|---|
| I. Agnostic core + adapters | PASS | `mbr-offline` is pure: no IO, no clock, no RNG (time and jitter are arguments). Each crate has its own ports: `IdempotencyStore` (mem + Postgres), `Store` for finished uploads (mem + `BlobStore`), and the TS `DeviceStore` (memory + IndexedDB), `Lock`, `Transport` and `Policy`. Axum is behind features. |
| II. Adoptable in one line | PASS | SC-005: one package import, one `.layer(IdempotencyLayer::new(store))` and one `outbox.enqueue(...)`. Each crate and the package gets `llms.md` (six sections) and a README doctest. The user guide is `docs/guides/offline.md`. |
| III. Modern Rust, strictly linted | PASS | Workspace lints and `forbid(unsafe_code)`. Each crate has a `#[non_exhaustive]` `thiserror` enum. Builders are used for the layer and for `Uploads`. Default features are minimal: `mbr-offline` has none, `mbr-idempotency` defaults to the mem store only, and `mbr-resumable` defaults to core plus disk staging. |
| IV. Test-first and deterministic | PASS | Every story starts with failing tests. The fixture table is the contract. Clock, sleep, random and transport are injected. Postgres tests are `#[ignore]` behind `integration`. Store retries use paused tokio time. |
| V. Observability | PASS | The FR-061 metrics, and `tracing` spans `idempotency.claim` (`outcome`) and `resumable.{start,chunk,complete,store}`. Browser telemetry is OTLP/JSON with a bounded buffer and a drop counter (FR-060). |
| Workspace layout | PASS | Libraries are in `crates/` and `packages/`. The wiring lives in the existing `apps/example-*`. |
| New-crate justification | PASS | `mbr-offline`: must build for wasm32 with no tokio/axum, so it cannot live in a server crate. `mbr-idempotency`: a general Tower layer, useful for any unsafe endpoint, not just offline clients; putting it in `mbr-server-layers` would pull sqlx into that crate's feature graph. `mbr-resumable`: owns disk staging and a protocol; no existing crate is a fit, and `mbr-blob-core` must stay transport-free. |

Post-design re-check: no violations. Recorded deviations:
- **R4**: the throughput floor is a new design, not a port. Offroad uses a fixed 300 s timeout.
- **R9**: the cross-tab lock uses Web Locks, with a single-tab fallback instead of a
  `BroadcastChannel` leader.

## Phase 0: Research

See [research.md](research.md):

| ID | Decision |
|---|---|
| R1 | WASM delivery: wasm-pack `--target web` into `packages/offline/wasm/`, lazy-loaded; enqueue never waits; a stub keeps typecheck and enqueue working without the build |
| R2 | One fixture table, run natively, through `wasm-pack test --node`, and by vitest |
| R3 | tus 1.0 compared and not adopted (FR-033) |
| R4 | Chunk timeout derived from the measured rate, with a throughput floor (new; offroad used a fixed 300 s) |
| R5 | The policy details: 409 split by problem code, captive portal, Retry-After, contract-hash hold |
| R6 | Upload ids: server-derived (offroad formula, scope in the key); a client device key for storage |
| R7 | Idempotency layer semantics: fingerprint, in-flight lease, which responses are stored |
| R8 | Postgres idempotency store and the `idempotent_insert` helper; the migration convention |
| R9 | Cross-tab lock: Web Locks; fallback is single-tab mode, safe because the server dedups |
| R10 | `DeviceStore`: hand-written IndexedDB adapter, quota errors surfaced |
| R11 | `offlineShell()` emits `sw.js` at build time; registration is a module, not inline (CSP) |
| R12 | Upload queue: offroad's queue ported onto the shared policy; scenario list |
| R13 | Telemetry buffer: bounded, drops oldest, OTLP/JSON logs and metrics |
| R14 | Determinism: injected ports in TS; pure functions in Rust; paused tokio time for retries |
| R15 | Types to TS through ts-rs into `packages/offline/src/generated/`, checked by `bindings-check` |
| R16 | E2E against the real `example-service`; the lossy link via Playwright route aborts with a seeded PRNG |

## Phase 1: Design

- [data-model.md](data-model.md): entities, state machines and the storage layouts.
- [contracts/policy.md](contracts/policy.md): `SendOutcome`, the fixture table format,
  backoff, limiter and timeout rules.
- [contracts/resumable-http.md](contracts/resumable-http.md): the upload HTTP protocol.
- [contracts/idempotency.md](contracts/idempotency.md): the `Idempotency-Key` layer and the SQL
  helper.
- [contracts/offline-ts.md](contracts/offline-ts.md): the `@mbround18/offline` API.
- [contracts/offline-shell.md](contracts/offline-shell.md): `offlineShell()` and the service
  worker.
- [quickstart.md](quickstart.md): the validation run.

## Project Structure

### Documentation (this feature)

```text
specs/014-offline-sync/
├── spec.md  plan.md  research.md  data-model.md  quickstart.md  tasks.md
└── contracts/{policy.md, resumable-http.md, idempotency.md, offline-ts.md, offline-shell.md}
```

### Source Code (repository root)

```text
crates/mbr-offline/
├── src/{lib.rs, outcome.rs, policy.rs, backoff.rs, limiter.rs, meter.rs, timeout.rs,
│        chunks.rs, crc.rs, id.rs, error.rs, wasm.rs (feature wasm), ts.rs (feature ts)}
├── fixtures/policy.json                 the shared fixture table (SC-001)
└── tests/{fixtures.rs, backoff.rs, limiter.rs, chunks.rs, id.rs, wasm.rs (wasm-bindgen-test)}
crates/mbr-idempotency/
├── src/{lib.rs, layer.rs, key.rs, fingerprint.rs, record.rs, store.rs, mem.rs,
│        pg.rs (feature postgres), create.rs (feature postgres), metrics.rs, error.rs}
├── migrations/0001_mbr_idempotency.sql
└── tests/{layer.rs, mem.rs, pg.rs (integration), create.rs (integration)}
crates/mbr-resumable/
├── src/{lib.rs, uploads.rs, manifest.rs, staging.rs, store.rs, mem.rs, blob.rs (feature blob),
│        router.rs (feature axum), sweep.rs, error.rs}
└── tests/{start.rs, chunks.rs, complete.rs, sweep.rs, router.rs, simulation.rs}
packages/offline/
├── src/{index.ts, policy.ts, wasm.ts, wasm-stub.ts, outbox.ts, uploads.ts, limiter.ts,
│        device-store.ts, idb.ts, memory-store.ts, lock.ts, transport.ts, ports.ts,
│        register.ts, generated/*.ts, react/{index.ts, useQueue.ts, useWakeLock.ts,
│        useLeaveWarning.ts, usePersistentStorage.ts, useOnline.ts},
│        telemetry/{index.ts, buffer.ts, otlp.ts}}
├── src/*.test.ts                          colocated vitest suites
├── wasm/                                  wasm-pack output (gitignored; make offline-wasm)
└── {package.json, tsconfig.json, vitest.config.ts, README.md, llms.md}
packages/vite-config/src/{offline-shell.ts, sw-template.ts, offline-shell.test.ts}
apps/example-service/src/{notes.rs, uploads.rs}
apps/example-web/src/pages/Offline.tsx
apps/example-web/tests/e2e/offline/{shell.spec.ts, outbox.spec.ts, uploads.spec.ts}
docs/guides/offline.md
Makefile: WASM_CRATES += mbr-offline; BINDINGS_CRATES += mbr-offline; offline-wasm,
          offline-wasm-test targets; e2e depends on offline-wasm
```

**Structure Decision**:
- The pure core is in `crates/mbr-offline`, so the browser gets exactly what the tests run.
- The two server crates are split by concern. An app can use the idempotency layer without
  uploads, and uploads without the layer (upload ids are already idempotent).
- One TS package with subpath exports (`/react`, `/telemetry`) keeps the outbox and the queue
  on one `DeviceStore` and one policy, while React stays optional.

## Complexity Tracking

| Deviation | Why needed | Simpler alternative rejected because |
|---|---|---|
| The throughput floor is designed here, not ported (R4) | US2.4 needs it; offroad only has a fixed 300 s timeout and a comment | A fixed timeout either kills chunks on a slow link or waits 5 min on a dead one |
| The WASM build is a local and CI step (`make offline-wasm`), not committed | Generated binaries in git drift and bloat; 012 already set "adopters run wasm-pack" | Generating TS from Rust instead (spec FR-012's fallback) gives two implementations of the policy |
| New dependencies: `crc32fast`, `wasm-bindgen-test` (dev) and `fake-indexeddb` (dev) | CRC-32 is on the chunk path on both sides; the fixture table must run in wasm32; IndexedDB has no Node implementation | Hand-rolled CRC tables, or IndexedDB tests only in Playwright, which is slower and less deterministic |
| Cross-tab fallback is single-tab mode, not a `BroadcastChannel` leader (R9) | Web Locks is in every target browser; the server dedups, so a rare double send is harmless | A leader election protocol is about 150 lines for browsers that the target list excludes |
