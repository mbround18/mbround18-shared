# Offline sync

Field apps lose signal in halls, basements and car parks. This guide covers keeping a React app
useful offline: small writes go through an **outbox**, files through an **upload queue**, and the
app shell loads from a service worker. API-level details are in
[`packages/offline/llms.md`](../../packages/offline/llms.md),
[`crates/mbr-offline/llms.md`](../../crates/mbr-offline/llms.md),
[`crates/mbr-idempotency/llms.md`](../../crates/mbr-idempotency/llms.md) and
[`crates/mbr-resumable/llms.md`](../../crates/mbr-resumable/llms.md).

- [The five rules](#the-five-rules)
- [Adding an outbox](#adding-an-outbox)
- [Uploading files](#uploading-files)
- [The offline shell](#the-offline-shell)
- [Data on the device](#data-on-the-device)
- [Showing the truth](#showing-the-truth)
- [Telemetry through `/otel/`](#telemetry-through-otel)
- [Building the WASM](#building-the-wasm)
- [Natural keys and `NULL`](#natural-keys-and-null)

## The five rules

1. **Write locally first, always.** Nothing the person does waits on the network.
2. **Every send is safe to repeat.** The server, not the client, guarantees there are no
   duplicates, through idempotency keys or content-derived IDs.
3. **One classification of responses**, shared by every queue: retry, hold, or give up and
   tell the person. The rules live in `mbr-offline` and run in the browser as WASM, so the
   server and the browser can never disagree.
4. **Be gentle with a choking network.** Parallelism adapts (AIMD), retries back off with
   jitter, and finishing one thing comes before starting six.
5. **Show the truth.** Show the pending count, the age of the oldest item, the rate, and what
   was dropped and why.

## Adding an outbox

It takes one import, one layer and one `enqueue`.

**Server.** Put `IdempotencyLayer` on the routes the outbox posts to. Retries carry the same
`Idempotency-Key`, so the handler runs once and every retry gets the stored response:

```rust
use mbr_idempotency::{IdempotencyLayer, PgIdempotencyStore};

let notes = Router::new()
    .route("/api/notes", post(create_note))
    .layer(IdempotencyLayer::new(PgIdempotencyStore::new(pool.clone())).require(true));
```

Keep the layer inside your auth layer, so keys are scoped to the signed-in user. Use
`MemIdempotencyStore` only for a single replica or for tests.

**Browser.** Create the outbox once per page load, and call `enqueue` where you would have
called `fetch`:

```ts
import { createOutbox, httpSender, indexedDbStore, wasmPolicy, webLock } from "@mbround18/offline";

const outbox = createOutbox<{ text: string }>({
  name: "notes",
  store: indexedDbStore("notes"),
  policy: wasmPolicy(),
  lock: webLock("notes"),
  send: httpSender({ url: () => "/api/notes" }),
});

await outbox.enqueue({ key: "notes", kind: "note", payload: { text } });
```

The item is in IndexedDB before `enqueue` resolves. One tab sends, coordinated by Web Locks. It
sends when the browser comes back online, on an interval, and whenever you call `flush()`.
Each response is classified:

| Outcome | When | What happens |
|---|---|---|
| done | 2xx with the expected body | The item is removed |
| retry | network error, timeout, 408, 425, 429, 5xx, a captive-portal HTML page | Sent again after `Retry-After`, or after a backoff from 0.5 s up to 15 s |
| hold | 401, 403, stale contract | Kept, not sent, until `release()` (for example, after signing in again) |
| rejected | other 4xx | Kept in `rejected()` with the server's reason until the person dismisses it |

## Uploading files

Files go through `mbr-resumable` on the server and `createUploadQueue` in the browser. The
protocol uploads chunks out of order, with a CRC-32 on each chunk. The upload ID comes from
the file's scope, name, size and modification time, so after a reload or a lost connection the
same file resumes rather than starting over:

```rust
let uploads = Uploads::builder(staging_dir, BlobStoreSink::new(blob_store)).build()?;
let app = Router::new().nest("/api/uploads", mbr_resumable::router(uploads.clone()));
tokio::spawn(uploads.clone().sweep_every(Duration::from_secs(3600)));
```

```ts
import { createUploadQueue, httpUploadTransport, indexedDbStore, wasmPolicy } from "@mbround18/offline";

const uploads = createUploadQueue({
  transport: httpUploadTransport("/api/uploads"),
  store: indexedDbStore("uploads"),
  policy: wasmPolicy(),
  scope: "sema-2026",
});
await uploads.add(input.files);
```

The queue keeps a copy of each file on the device until the server reports it as stored.
Smaller files go first. Chunk parallelism adapts between 1 and 6, and no new file starts while
the measured rate is below the starvation floor. `retry(uid)` sends a failed file again.

Chunks are sent as `application/octet-stream`. `mbr-server-layers`' default origin gate refuses
browser mutations that are not JSON, so allow binary bodies on the chunk route only, and keep
the origin checks. `apps/example-service/src/uploads.rs` (`origin_policy`) shows how. A
cross-site page still cannot send one without passing a CORS preflight.

## The offline shell

The outbox keeps data. The shell keeps the app itself loadable without a network:

```ts
// vite.config.ts
import { offlineShell, vitePreset } from "@mbround18/vite-config";
export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin, command }), { plugins: [offlineShell()] }));

// main.tsx
import { registerOfflineShell } from "@mbround18/offline";
registerOfflineShell().catch(console.warn); // online-only if it fails
```

The service worker serves navigations network-first and falls back to the cached `/`. It
serves `/assets/` cache-first. It never intercepts or caches `/api/`, `/auth/`, `/graphql`,
`/mcp`, `/otel/`, non-`GET` requests or anything with an `Authorization` header, so no response
belonging to a user ends up in Cache Storage. Pass `exclude: ["/uploads/"]` to add paths of
your own. The plugin does nothing under `vite dev`.

## Data on the device

**Queued items and file copies are stored unencrypted** in the browser's IndexedDB. Anyone
with access to the device profile can read them until they are sent. Browsers provide no key
storage that would make encryption meaningful against that threat, so the library doesn't
pretend to encrypt.

- On sign-out, call `outbox.clear()`. It throws `UnsentItemsError` while items are still
  unsent. Show the person what would be lost, then call `clear({ confirm: true })` if they agree.
- Ask for persistent storage with `usePersistentStorage()`. When the browser says `denied`,
  tell the person that unsent items may be evicted under storage pressure.
- Don't queue secrets, tokens or anything you would not want left on a shared device.

## Showing the truth

The hooks in `@mbround18/offline/react` give the UI the numbers:

```tsx
const stats = useQueue(outbox); // pending, held, rejected, oldestAgeMs, rateBps, sending, policy
useWakeLock(stats.sending > 0); // keep the screen on during a long send
useLeaveWarning(stats.pending + stats.held > 0); // warn before closing the tab with unsent work
const { online } = useOnline({ queues: [outbox] }); // a successful send also counts as online
```

Show "N waiting to send", the age of the oldest item, and each rejected item with its reason
and a dismiss button. When `stats.policy` is `unavailable`, the WASM failed to load: nothing is
sent and nothing is lost, so say so.

## Telemetry through `/otel/`

`@mbround18/offline/telemetry` buffers logs and metrics in memory (500 entries; when full, the
oldest go first and are counted as `offline_telemetry_dropped_total`). It flushes every 10 s,
when the page is hidden and on `pagehide`, using `sendBeacon` with a `fetch` keepalive
fallback. `instrumentQueue(buffer, queue, name)` records `offline_queue_depth`,
`offline_queue_oldest_seconds`, `offline_send_total{outcome}`, `upload_parallel_limit` and
`upload_bytes_total`. Attribute keys are allow-listed and values are cut to 64 characters.

The browser posts OTLP/JSON to `/otel/v1/logs` and `/otel/v1/metrics` on its own origin, never
to the collector. Put a proxy there that forwards to the collector's OTLP/HTTP port and does
the following:

- **requires a session**: the CSRF layer already rejects anonymous and cross-site posts;
- **limits the body size and rate**: for example, 64 KiB and a few requests per minute per
  session;
- **sets `service.name` and the resource attributes itself**, rather than trusting the browser.

The example service answers 204 on both paths and discards the body.

## Building the WASM

`wasmPolicy()` loads `mbr-offline` compiled to WebAssembly. Build it with:

```sh
make offline-wasm        # needs wasm-pack; writes packages/offline/wasm and wasm-node
make offline-wasm-test   # the shared policy table against the WASM build
```

Vite bundles the `.wasm` file as an asset, and it loads on the first send, so typing never waits
for it.

## Natural keys and `NULL`

Some creates are naturally idempotent: scanning the same badge at the same event twice should
give one lead. `idempotent_insert` builds an `INSERT … ON CONFLICT … DO UPDATE … RETURNING
(xmax <> 0) AS again` for them, and the handler answers 201 or 200 based on `again`.

**Caveat:** `NULL` never conflicts in Postgres. If a conflict column can be `NULL`, two scans
create two rows. Make those columns `NOT NULL`, or use a `UNIQUE NULLS NOT DISTINCT` index
(Postgres 15 and later).
