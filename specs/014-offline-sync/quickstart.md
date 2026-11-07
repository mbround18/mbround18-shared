# Quickstart: Validate Offline-First Capture and Sync

Run from the repository root. Contracts: [contracts/](contracts/). Types:
[data-model.md](data-model.md).

## Prerequisites

- Rust 1.99.1 with `wasm32-unknown-unknown`, `wasm-pack` (already used by 012's guide).
- Node ≥ 24, pnpm 12.4.2, Playwright browsers (`pnpm exec playwright install chromium`).
- Docker only for the Postgres idempotency tests (`make integration`).

## 1. Shared policy, native and wasm32 (SC-001)

```sh
cargo test -p mbr-offline                     # fixture table, backoff, limiter, CRC, ids
make wasm-check                               # mbr-offline builds for wasm32 with `wasm`
make offline-wasm-test                        # same fixture table via wasm-pack test --node, then vitest
```

Expected: every fixture case passes in all three runners; vitest does not report the
`policy fixtures` suite as skipped.

## 2. Server crates

```sh
cargo test -p mbr-idempotency                 # layer against the mem store: replay, mismatch, in-flight, release
cargo test -p mbr-resumable                   # start/put_chunk/status/complete, sweep, 1000-run simulation (SC-002)
make integration                              # adds PgIdempotencyStore conformance and idempotent_insert
```

Expected: the simulation reports 0 lost and 0 duplicated effects for 1,000 seeded runs.

## 3. TypeScript package

```sh
pnpm --filter @mbround18/offline test         # outbox, uploads (offroad scenarios), stores, hooks, telemetry
pnpm --filter @mbround18/vite-config test     # offlineShell emitted worker rules
make web-check
```

## 4. Reference app (SC-003, SC-004, SC-005)

```sh
make offline-wasm
make e2e                                      # includes the `offline` area
pnpm --filter example-web exec playwright test --project offline   # the area alone
```

Expected:
- `shell.spec`: offline reload shows the Offline page with "N waiting to send" in < 1 s; no
  `/api/` URL in `caches`.
- `outbox.spec`: three notes queued offline arrive once each after reconnect; the replayed
  send after a dropped response is marked `again`.
- `uploads.spec`: 50 MB arrives with matching CRC through ~30% chunk aborts; the parallel
  limit stays within ±1 over the last 10 s.

## 5. Adoption check (SC-005)

Read `apps/example-web/src/pages/Offline.tsx` and `apps/example-service/src/notes.rs`: the
outbox is one import plus one `enqueue`, the server side is one `.layer(IdempotencyLayer::new(..))`.
`docs/guides/offline.md` walks through the same, including the device-data-is-unencrypted note.
