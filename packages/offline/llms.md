## Purpose
Browser offline sync for React apps: writes and uploads made offline are kept on the device and sent when the network returns, safely, exactly once. `createOutbox({ name, store, policy, lock, send })` is a durable, ordered queue of small JSON writes: `enqueue({ key, kind, payload })` stores the item in IndexedDB with a UUIDv7 `Idempotency-Key`, and a single tab (Web Locks) flushes it on `online`, on an interval and on `flush()`. Each attempt is classified by the Rust policy core (`mbr-offline`, loaded as WASM by `wasmPolicy()` on the first send) into done, retry (backoff or `Retry-After`), hold (signed out, forbidden, stale contract; resumed by `release()`) or rejected (kept for the user to see and `dismiss`). `createUploadQueue({ transport, store, policy, scope })` uploads `File`s in out-of-order CRC-checked chunks against `mbr-resumable` (`httpUploadTransport("/api/uploads")`), resumes after a reload from the device copy, adapts chunk parallelism (AIMD, 1–6) and holds new files while the link is starved. Both queues expose `stats()` / `subscribe()` (`QueueStats`: pending, held, rejected, oldest age, sending, rate, parallel, policy state) and `onSend()` (`SendEvent`). `@mbround18/offline/react` adds `useQueue`, `useOnline`, `usePersistentStorage`, `useWakeLock` and `useLeaveWarning`. `@mbround18/offline/telemetry` buffers logs and metrics (`createTelemetryBuffer`, `otlpTransport`, `instrumentQueue`) and sends OTLP/JSON to a same-origin `/otel/` proxy. `registerOfflineShell()` registers the service worker that `@mbround18/vite-config`'s `offlineShell()` plugin emits.

## When not to use
- Do not use it for data that must stay secret on a shared device: queued items and file copies are stored unencrypted in IndexedDB. Clear them on sign-out with `clear({ confirm: true })`.
- Do not use the outbox for large bodies; use the upload queue for files.
- Do not point it at endpoints without `mbr-idempotency` (or a natural-key `idempotent_insert`); a retry after a lost response would create a duplicate.
- Do not send telemetry straight to a collector; post to a same-origin proxy that adds auth and limits.
- Do not run two outboxes with the same `name` and different stores; the name keys the lock and the store.

## Features
- `.`: `createOutbox`, `createUploadQueue`, `httpSender`, `httpUploadTransport`, `indexedDbStore`, `memoryStore`, `webLock`, `noLock()`, `wasmPolicy`, `uuidv7`, `registerOfflineShell` and the generated wire types.
- `./react`: the hooks (React 19, optional peer).
- `./telemetry`: the telemetry buffer, OTLP/JSON encoding and queue instrumentation. Attribute keys are allow-listed; values are cut to 64 characters; when full, the oldest entries are dropped and counted as `offline_telemetry_dropped_total`.
- `./testing`: `FakeClock`, `scriptedPolicy`, `mulberry32` for deterministic tests.

## Environment
None. The WASM is built by `make offline-wasm`; the service worker is enabled by the Vite plugin.

## Wiring example
```ts
import { createOutbox, httpSender, indexedDbStore, wasmPolicy, webLock } from "@mbround18/offline";
import { useLeaveWarning, useQueue } from "@mbround18/offline/react";
import { createTelemetryBuffer, instrumentQueue, otlpTransport } from "@mbround18/offline/telemetry";

const outbox = createOutbox<{ text: string }>({
  name: "notes",
  store: indexedDbStore("notes"),
  policy: wasmPolicy(),
  lock: webLock("notes"),
  send: httpSender({ url: () => "/api/notes" }),
});
instrumentQueue(
  createTelemetryBuffer({ transport: otlpTransport({ logs: "/otel/v1/logs", metrics: "/otel/v1/metrics" }) }),
  outbox,
  "notes",
);

export function Notes() {
  const stats = useQueue(outbox);
  useLeaveWarning(stats.pending + stats.held > 0);
  const save = (text: string) => outbox.enqueue({ key: "notes", kind: "note", payload: { text } });
  return <p>{stats.pending + stats.held} waiting to send</p>;
}
```

## Test adapter
`memoryStore()`, `noLock()`, and from `@mbround18/offline/testing` a `FakeClock` passed as `ports` (`advance(ms)` fires due sleeps) and `scriptedPolicy()` (classifies without WASM). With a fake `send`, every retry, hold and rejection path runs deterministically in Vitest; `outbox.sim.test.ts` is a seeded simulation over `mulberry32`.
