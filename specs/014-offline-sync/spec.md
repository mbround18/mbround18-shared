# Feature Specification: Offline-First Capture and Sync

**Feature Branch**: `014-offline-sync`

**Created**: 2026-11-06

**Status**: Approved for build (2026-11-07); open questions resolved below

**Input**: User: "event leads is all about badge scanning and how we can build sustainable apps that work on limited network connections. That's what all of that offroad repo is about: everything offline that syncs when conference wifi finally gives you a crumb of service."

**Reference implementation** (`~/development/offroad`, built and used at SEMA 2026):

| Offroad file | Pattern |
|---|---|
| `packages/uploader/src/queue.ts` (+ `queue.test.ts`) | resumable chunked upload queue; AIMD parallelism (`Limiter`); `Refused` versus retryable; jittered backoff; a throughput floor; `allowed()` holds (e.g. video only on Wi-Fi); `prepare()` that shrinks a file by the measured rate |
| `crates/showcase-upload/src/lib.rs` | server side: `start` derives the upload id from the file, so asking again finds it; out-of-order CRC-32 chunks are staged on disk; `status` lists the chunks received; `complete` joins them and copies through a `Store` port, retrying |
| `apps/admin/src/persist.ts` | picked files copied into IndexedDB until stored, so a reload, crash or tab kill resumes without picking again; `navigator.storage.persist()` |
| `apps/admin/src/useQueue.ts` | live queue stats, a rolling rate, a wake lock while sending, and a leave warning |
| `apps/admin/public/sw.js` | offline app shell: navigations are network-first and fall back to the cached shell, hashed `/assets/` are cache-first, and `/api/` is never cached |
| `packages/telemetry/src/index.ts` | events batched in memory and flushed through a `Transport` port as OTLP/JSON |
| `apps/admin/src/Leads.tsx` + `apps/showcase-admin/src/leads.rs` | small-mutation outbox; idempotent create via `ON CONFLICT … RETURNING (xmax <> 0)` → `again: true` |

**Depends on**: 001, 003 (errors, problem bodies), 004 (OpenTelemetry), 005 (server, Tower layers), 007-storage (Postgres via `sqlx`, object store port), 012-ts-packages (`api-client`, `vite-config`, WASM, contracts)

**Consumers**: 015-encounter-capture (first), offroad's photo/video uploads, any future field app.

## Context

Venue networks don't fail cleanly: they give a crumb of service, then nothing, then six seconds of something. An app that treats the network as available, or as down, loses work in both directions. It either blocks the person on a spinner or silently drops what they did.

Offroad solved this three times, in three shapes:
- **small mutations**: lead scans, in an outbox;
- **large files**: photos and videos, in resumable chunks;
- **the app itself**: an offline shell.

Each of these is a reusable pattern, and the two queues each invented their own retry rules, which already disagree (on a 409, for instance). This spec lifts one set of rules, one device-storage story and one server-side idempotency story into the shared library, so the next field app gets offline-first behaviour by default instead of by rediscovery.

**Design rules** (these are the spec in one breath):
1. **Write locally first, always.** Nothing the person does waits on the network.
2. **Every send is safe to repeat.** The server, not the client, guarantees no duplicates (idempotency keys, content-derived ids).
3. **One classification of responses**, shared by every queue: retry, hold, or give up and tell the person.
4. **Be gentle with a choking network.** Adapt concurrency (AIMD), back off with jitter, and prefer finishing one thing over starting six.
5. **Show the truth.** Pending count, oldest item age, rate, and what was dropped and why.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Small mutations never block and never duplicate (Priority: P1)

An app author queues a mutation (a lead scan, a note, a toggle) through one outbox call. It is persisted on the device, the UI updates at once, and it is sent whenever there is service, as many times as needed, with exactly one effect on the server.

**Why this priority**: This is the pattern every field app needs first, and 015 cannot ship without it.

**Independent Test**: A scripted transport returns network error, 503, 409, 429 with Retry-After, 422, then 201. Check which items are kept, dropped and reported. Replay the same item against a Postgres-backed endpoint and get one row and `again: true`.

**Acceptance Scenarios**:

1. **Given** the device is offline, **When** a mutation is queued, **Then** it is durable on the device before the call returns, and a reload, a crash or the OS killing the tab does not lose it.
2. **Given** queued items, **When** the app starts, comes online, becomes visible, a new item is queued, or the flush interval (default 20 s) passes, **Then** the outbox flushes in order for each key.
3. **Given** the response policy (FR-010), **When** an item gets a retryable answer, **Then** the flush stops and backs off. On "done" the item is removed. On "rejected" it is dropped and shown to the person with the server's reason.
4. **Given** a send succeeded but the response was lost, **When** it is retried with the same idempotency key, **Then** the server returns the original result, marked `again: true`.

### User Story 2 - Large files resume across reloads and devices (Priority: P1)

A person picks 200 photos and walks the floor. Uploads continue in chunks whenever there is signal. A reload, or switching to a laptop and picking the same files, resumes from the chunks the server already has.

**Why this priority**: Media is the bulk of what field apps send, and it fails worst on bad networks.

**Independent Test**: Use offroad's `queue.test.ts` scenarios, ported: fail chunks at random, kill and restore the queue, pick the same file on a "second device", and assert every byte arrives exactly once with a matching CRC.

**Acceptance Scenarios**:

1. **Given** a file, **When** an upload starts, **Then** the upload id is derived from the file's identity (name, size, modification time, and the scope, e.g. event), so starting again finds the same upload.
2. **Given** chunks in flight, **When** one fails, **Then** only that chunk is retried, and chunks may arrive out of order and in parallel, each checked by CRC-32.
3. **Given** a run of successes, **Then** parallelism grows by one. After a failure it halves, within `[min, max]`. On a network that chokes on six streams, it settles on what works.
4. **Given** the measured rate is below the throughput floor (offroad uses about 3.5 KB/s for 1 MiB chunks), **When** a chunk times out, **Then** it is not counted as a server failure, and the queue waits instead of thrashing.
5. **Given** an `allowed(item)` hold (e.g. video only on Wi-Fi), **When** it is false, **Then** the item waits without failing, and `recheck()` resumes it when conditions change.
6. **Given** every chunk is in, **When** `complete` runs, **Then** the server joins the chunks, copies the file through a store port with retries, and the client polls `status` until it reads `done`, then deletes its device copy.

### User Story 3 - The app opens with no network (Priority: P2)

The installed web app opens on a dead network and shows its queue state, not the browser's error page. A new build shows up as soon as the network allows.

**Independent Test**: In Playwright, set the context offline after the first load, reload, and expect the shell with the queue count. Go back online and a new build is picked up on the next navigation. `/api/` responses are never in the cache.

**Acceptance Scenarios**:

1. **Given** the app has loaded once, **When** it is opened offline, **Then** navigations are served from the cached shell.
2. **Given** hashed `/assets/`, **Then** they are cache-first. Navigations are network-first, so deploys are not stuck behind a stale cache.
3. **Given** any API, auth or GraphQL path, **Then** the service worker never caches it and never answers for it.

### User Story 4 - The device keeps what it promised (Priority: P2)

Queued data survives storage pressure, the phone sleeping, and the person closing the tab. Each of these is either prevented or announced.

**Acceptance Scenarios**:

1. **Given** the outbox or file store is in use, **Then** the app requests persistent storage and reports if it was refused.
2. **Given** a send is in progress, **Then** a screen wake lock is held (where the device supports it) and released when the queue is idle.
3. **Given** work is pending, **When** the person tries to leave, **Then** a leave warning is shown. The work would resume later, but later is not now.

### User Story 5 - People and operators can see the queue (Priority: P2)

The UI shows pending count, oldest age, live rate, and dropped items with reasons. Operators see the same as OpenTelemetry metrics, batched and sent when there is service.

**Acceptance Scenarios**:

1. **Given** items are pending, **Then** the UI shows "N waiting to send", plus the rate while sending.
2. **Given** the device was offline, **When** it reconnects, **Then** buffered telemetry is flushed in batches, and the device never holds more than a bounded buffer (the oldest entries are dropped first and counted).

### Edge Cases

- Two tabs of the same app share one outbox. Only one flushes at a time (Web Locks, or a `BroadcastChannel` leader).
- The device clock is wrong. Items carry the device time for display and ordering, and the server stamps its own time. Nothing depends on the clocks agreeing.
- The server is reached but its database is not. A 503 is retryable and must not drop anything.
- Session expiry mid-queue: a 401 is held, not dropped. The person signs in again (012 `auth-client`) and the queue resumes.
- A schema change between queueing and sending: items carry the contract hash (012), and an item with an unknown, stale shape is surfaced, never silently dropped.
- Storage quota runs out. Queueing fails loudly with a message, never silently.
- A captive portal answers 200 with HTML. A response that isn't the expected content type is treated as a network error.

## Requirements *(mandatory)*

### Functional Requirements

**Response policy (one set of rules for every queue)**
- **FR-010**: A pure function MUST classify a send attempt as `Done`, `Retry { after? }`, `Hold(reason)` or `Rejected(reason)`:
  - **`Done`**: 2xx.
  - **`Retry`**:
    - network errors, timeouts, and captive-portal or wrong-content-type answers;
    - 408, 425, 429 (honouring `Retry-After`), 5xx;
    - 409 for in-progress or locked conflicts.
  - **`Hold`**: 401/403 (re-authenticate), and an `allowed()` veto.
  - **`Rejected`**: any other 4xx, carrying the problem body.

  Queues MAY override per status, but they MUST record why.

  This resolves offroad's two divergent rules: leads kept 409, while uploads dropped every `Refused` except 408 and 429.
- **FR-011**: Backoff MUST be exponential with jitter: base 500 ms, a cap of 15 s, and a factor of 0.5–1.5. Sleep and random sources are injectable for deterministic tests.
- **FR-012**: The policy MUST be one Rust implementation, exported to the browser through the 012 WASM path, or as generated TS with shared fixtures if WASM proves too heavy for the outbox's hot path. The plan decides, and both sides run the same fixture table.

**Outbox (small mutations)**
- **FR-020**: `outbox.enqueue({ key, kind, payload })` MUST persist before resolving. The storage is IndexedDB in browsers, behind a `DeviceStore` port, so native or Tauri apps use SQLite.
- **FR-021**: Every item MUST carry an idempotency key, either derived from content (for example an encounter's `(tenant, context, raw)`) or a client UUID v7. The key is sent as `Idempotency-Key`.
- **FR-022**: Flushing MUST be serialised per outbox (one flusher across tabs), with FIFO order per key. Triggers are start, `online`, `visibilitychange` to visible, enqueue, and an interval.
- **FR-023**: Dropped items MUST be kept in a "rejected" list with the reason until the person dismisses them.

**Resumable uploads**
- **FR-030**: The client queue MUST support:
  - fixed-size chunks with CRC-32;
  - parallelism across files;
  - AIMD limits (`parallel`, `minParallel`, `maxParallel`);
  - a per-chunk timeout with a throughput floor;
  - `prepare(file, rate)` and `allowed(item)` hooks;
  - `retry(uid)` and `recheck()`.
- **FR-031**: The server crate MUST provide:
  - `start`, which is idempotent with an id derived from the file;
  - `put_chunk`, which checks the CRC and is idempotent per chunk;
  - `status`, which returns the received bitmap and a state of `receiving | storing | done | failed`;
  - `complete`, which joins the chunks and copies through a `Store` port with retries.

  Chunks are staged on local disk and cleaned up on completion and on expiry.
- **FR-032**: Picked files MUST be copied into device storage until the server says `done`, then deleted. Browsers such as Android Chrome expose no durable file handle.
- **FR-033**: The protocol SHOULD be evaluated against **tus 1.0** during planning. Adopt it if it covers FR-031 without losing out-of-order parallel chunks; otherwise record why not.

**Server-side idempotency**
- **FR-040**: A Tower layer MUST honour `Idempotency-Key` for unsafe methods. It stores the first response per `(principal, key)` for a TTL and replays it, with `Idempotent-Replayed: true`. The store is a port, with Postgres as the first adapter (Redis only where a project already has it).
- **FR-041**: A `sqlx` helper MUST provide idempotent create for natural keys: `INSERT … ON CONFLICT (…) DO UPDATE SET <no-op> … RETURNING …, (xmax <> 0) AS again`, so domain endpoints like 015's return `again: true` without the generic layer.

**App shell and device**
- **FR-050**: The 012 Vite preset MUST gain an opt-in service worker that implements US3:
  - network-first navigations;
  - cache-first hashed assets;
  - an exclude list (`/api/`, `/auth/`, `/graphql`, `/mcp`) applied before anything else;
  - a versioned cache name, with old caches removed on activate.
- **FR-051**: React hooks MUST cover `useQueue` (stats and rate), `useWakeLock(on)`, `useLeaveWarning(on)`, `usePersistentStorage()` and `useOnline()` (which treats `navigator.onLine` as a hint, not a truth).

**Observability**
- **FR-060**: The browser MUST buffer OpenTelemetry metrics and logs in a bounded buffer and flush them through a `Transport` port (OTLP/JSON to a same-origin proxy), dropping the oldest entries first and counting the drops. No IDs, cookies or IP addresses go into events.
- **FR-061**: The metrics MUST include:
  - `offline_queue_depth{queue}` and `offline_queue_oldest_seconds{queue}`;
  - `offline_send_total{queue,outcome=done|retry|hold|rejected}`;
  - `upload_parallel_limit`;
  - `upload_bytes_total`;
  - `idempotent_replay_total` (server).

**Security**
- **FR-070**: Data at rest on the device MUST be minimal and deleted on success. Device data is not encrypted at rest: browsers offer no protected key storage, so encryption would mean a key next to the data. This is documented, not hidden. Native adapters MUST use the platform keystore. Sign-out MUST clear the outbox only after warning that unsent items will be lost.
- **FR-071**: The service worker MUST NOT cache authenticated responses. Its exclude list is tested.

### Key Entities

- `OutboxItem { key, kind, payload, created_at, attempts, last_error?, state }`
- `Upload { id, name, size, chunk_size, chunks, received: bitmap, state }`
- `SendOutcome`
- `DeviceStore` (port)
- `IdempotencyStore` (port)
- `Transport` (port)

### Proposed library shape (final names belong to `/speckit-plan`)

| Unit | Kind | Contents |
|---|---|---|
| `crates/mbr-offline` | core, no IO, `wasm` feature | `SendOutcome` policy, backoff, the AIMD `Limiter` model, the chunk plan and CRC, id derivation; the fixture table |
| `crates/mbr-idempotency` | Tower layer + port | `Idempotency-Key` replay layer; `IdempotencyStore` port; the `sqlx` idempotent-create helper behind a `postgres` feature |
| `crates/mbr-resumable` | server core + port | `start` / `put_chunk` / `status` / `complete`, disk staging, a `Store` port (adapter over 007's object store); an Axum router behind a feature |
| `packages/offline` | TS | outbox, upload queue, `DeviceStore` (IndexedDB adapter), cross-tab lock, React hooks, the buffered telemetry transport |
| `packages/vite-config` | TS (extend 012) | opt-in `offlineShell()` service worker |

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: One fixture table of (status, headers, body content type) → outcome passes in Rust and in the browser build.
- **SC-002**: Across 1,000 randomised sequences of offline, online, reload, duplicate send and lost response, there are zero lost items and zero duplicate server effects. This applies to both the outbox and uploads.
- **SC-003**: On a simulated lossy link (Playwright route throttling, about 30% chunk failure), a 50 MB batch finishes, and parallelism converges to a steady value rather than oscillating at the maximum.
- **SC-004**: The installed app opens offline in under 1 s from cache, and the Playwright offline-reload test passes.
- **SC-005**: Adding offline capture to a new app takes one package import, one Tower layer and one `enqueue` call. The quickstart demonstrates it in `apps/example-web`.
- **SC-006**: Tests are deterministic: injected clock, sleep, random and transport, with no real timers or network.

## Assumptions

- Browser-first, with native (Tauri, Android) behind the same ports later. Offroad's Android admin spec is deferred until after Nov 10.
- Last-writer-wins for human edits that sync later. CRDT or merge semantics are out of scope until a real conflict appears. Conflicts are surfaced through `Hold` and are never silently merged.
- Background Sync and Background Fetch are progressive enhancements only. They are not on iOS Safari, so correctness never depends on them.

## Decisions (resolved with the user, 2026-11-07)

1. **Policy in the browser: WASM.** `mbr-offline` is the one implementation of the response policy, backoff, the AIMD limiter model, the chunk plan, CRC-32 and id derivation. It reaches the browser through 012's WASM path. Enqueue never waits on the WASM init; only flushing does. The shared fixture table (SC-001) still runs on both sides.
2. **Upload protocol: offroad's.** `start` / `put_chunk` / `status` / `complete`, with out-of-order parallel CRC-32 chunks, as proven at SEMA 2026. tus 1.0 is not adopted: its core uploads sequentially by offset, so parallel out-of-order chunks need the concatenation extension, and checksums need the checksum extension. The plan records the comparison (FR-033).
3. **Device data: unencrypted in browsers, documented** (FR-070 as written). A WebAuthn PRF key is not used: it only protects data while signed out, and PRF support is still uneven.
4. **Offroad: migrates later, separately.** 014 is built and shipped here. Moving offroad onto these packages is its own task in that repo.
