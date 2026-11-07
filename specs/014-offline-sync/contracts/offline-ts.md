# Contract: `@mbround18/offline`

`type: module`, exports TS source (012 convention). Subpaths: `.`, `./react`, `./telemetry`.
Types: [../data-model.md](../data-model.md).

## Outbox (US1, FR-020–023)

```ts
import { createOutbox, httpSender, indexedDbStore, webLock, wasmPolicy } from "@mbround18/offline";

const outbox = createOutbox<{ text: string }>({
  name: "notes",
  store: indexedDbStore("example"),
  policy: wasmPolicy(),                               // lazy; enqueue never awaits it
  lock: webLock("notes"),
  send: httpSender({ url: () => "/api/notes", method: "POST", expect: "json" }),
  contract: CONTRACT_SDL_HASH,                        // optional (012); mismatch → Hold(StaleContract)
  interval: 20_000,
});
await outbox.enqueue({ key: "note", kind: "create", payload: { text }, idempotencyKey? });
```

| Member | Behaviour |
|---|---|
| `enqueue(input)` | one IndexedDB transaction; resolves with the `OutboxItem`; rejects `StorageFullError`; then schedules a flush |
| `flush()` | under `lock`; waits `policy.ready`; per item in `seq` order: send with `Idempotency-Key`, classify; `Done` → delete; `Retry` → block that `key` for the rest of the pass (a network-class retry ends the pass, since every other send would fail too), sleep `retryDelayMs`, then flush again; an item the server asked to slow down (503, 429, ...) is skipped by every pass until its delay ends (in memory, so a reload clears it); `Hold` → mark `held`, keep, continue with other keys; `Rejected` → move to `rejected` |
| triggers | start, `online`, `visibilitychange` → visible, enqueue, `interval` |
| `stats()` / `subscribe(fn)` | `QueueStats` (`policy` says whether the WASM policy loaded; while it is `unavailable` nothing is sent); called after every change (and on `BroadcastChannel` hints) |
| `rejected()` / `dismiss(id)` | FR-023 |
| `release(reason?)` | re-evaluate held items (e.g. after sign-in) |
| `clear({ confirm: true })` | sign-out (FR-070); without `confirm` throws `UnsentItemsError` with the count |
| `stop()` | removes listeners and timers |

FIFO is per `key`: a held or retrying item blocks later items with the same `key` only.

`httpSender` uses `fetch` with `credentials: "same-origin"`, `redirect: "manual"`, the 012
`x-requested-with` marker, reads `content-type`, `retry-after`, and the problem `code` from
`application/problem+json` bodies, and maps aborts to `timed_out`.

## Upload queue (US2, FR-030, FR-032)

```ts
const uploads = createUploadQueue({
  transport: httpUploadTransport("/api/uploads"),
  store: indexedDbStore("example"),
  policy: wasmPolicy(),
  scope: "sema-2026",
  files: 3, parallel: 4, minParallel: 1, maxParallel: 6, poll: 1500,
  prepare?: (file, rateBps | null) => Promise<File>,
  allowed?: (item) => boolean,
});
await uploads.add(fileList);   // copied to the device store before resolving
await uploads.restore();       // re-adds stored files after a reload
```

Methods (offroad's): `add`, `restore`, `pause`, `resume`, `hold(uid)`, `release(uid)`,
`recheck()`, `retry(uid)` (failed only), `clearFinished()`, `idle(): Promise<void>`,
`subscribe(fn)`, `stats()`. `UploadTransport` port: `start(req)`, `status(id)`,
`chunk(id, n, body, crc, signal)`, `complete(id)`; each returns raw response facts for `classify`.

## Ports and adapters

`DeviceStore`: `indexedDbStore(name)`, `memoryStore()`. `Lock`: `webLock(name)`, `noLock()`.
`Policy`: `wasmPolicy({ load?, overrides? })`; `scriptedPolicy()` (pure TS, `@mbround18/offline/testing`) for tests. `Ports`: `{ clock, sleep, random }`, default real.
`registerOfflineShell(url = "/sw.js")`: registers when `serviceWorker` exists and not on
`localhost` dev servers unless `{ dev: true }`.

## React (`@mbround18/offline/react`, FR-051)

`useQueue(queue) → QueueStats & { rateBps }` (rate sampled every 1 s over 8 s, injected clock),
`useWakeLock(on)` (re-acquired on `visibilitychange`; no-op where unsupported),
`useLeaveWarning(on)` (`beforeunload` `preventDefault`), `usePersistentStorage() →
"granted" | "denied" | "unsupported" | "pending"`, `useOnline() → { online, lastChange }`
(`navigator.onLine` is a hint; a successful send also sets `online`).

## Telemetry (`@mbround18/offline/telemetry`, FR-060/061)

`createTelemetryBuffer({ transport, max = 500, batch = 20, interval = 10_000, resource })`
with `log(name, attrs)`, `gauge(name, value, attrs)`, `count(name, delta, attrs)`, `flush()`,
`dropped`. `otlpTransport({ logs, metrics })`. `instrumentQueue(buffer, queue, name)` records
`offline_queue_depth{queue}`, `offline_queue_oldest_seconds{queue}`,
`offline_send_total{queue,outcome}`, `upload_parallel_limit`, `upload_bytes_total`. Attribute
keys are allow-listed; values are truncated to 64 characters.
