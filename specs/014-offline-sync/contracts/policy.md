# Contract: Response Policy, Backoff, Limiter and Timeouts (`mbr-offline`)

One implementation in Rust, called natively by the server crates and through WASM by
`@mbround18/offline`. Types are in [../data-model.md](../data-model.md).

## Rust API

```rust
use mbr_offline::{Attempt, Expect, SendOutcome, Policy, Backoff, Limiter, LimiterConfig, Meter,
                  TimeoutRule, ChunkPlan, Crc32, crc32_hex, upload_id};

let policy = Policy::default();                       // or Policy::builder().override_status(..).build()
let outcome: SendOutcome = policy.classify(&attempt);
let delay = Backoff::default().delay_ms(failures, jitter);          // jitter ∈ [0, 1)
let delay = policy.retry_delay_ms(&outcome, failures, jitter);      // max(Retry-After, backoff), ≤ 1 h
```

## WASM exports (`--features wasm`, camelCase)

`classify(attempt, overrides?) -> SendOutcome`, `retryDelayMs(outcome, failures, jitter)`,
`backoffMs(failures, jitter)`, `chunkTimeoutMs(bytes, rate?)`, `starved(rate?)`,
`chunkPlan(size, chunkSize) -> { size, chunkSize, chunks }`, `crc32(bytes: Uint8Array) -> string`,
class `Crc32 { update(bytes); finish(): string }`, class `Limiter { constructor(cfg); limit;
success(); failure() }`, class `Meter { constructor(windowMs?); add(atMs, bytes); rate(nowMs): number | undefined }`,
`uploadId(key, size, modifiedMs, chunkSize) -> string`. Shapes serialise with
`json_serializer()` (plain objects, `number` not `BigInt`).

## Default classification (FR-010, R5)

Evaluated top to bottom; first match wins. Overrides are checked before row 3.

| # | Condition | Outcome |
|---|---|---|
| 1 | `!allowed` | `Hold(NotAllowed)` |
| 2 | `stale_contract` | `Hold(StaleContract)` |
| 3 | `status == None` (network error) | `Retry { network: true, reason: "network" }` |
| 4 | `timed_out` | `Retry { network: true, reason: "timeout" }` (`starved` only changes the reason to `"timeout-starved"`; both are network-class, so no tries are spent) |
| 5 | 3xx | `Retry { network: true, reason: "redirect" }` (captive portal) |
| 6 | 2xx and `expect == Json` and content type is not `application/json` or `application/*+json` | `Retry { network: true, reason: "captive-portal" }` |
| 7 | 2xx | `Done` |
| 8 | 401 | `Hold(Unauthenticated)` |
| 9 | 403 | `Hold(Forbidden)` |
| 10 | 408, 425, 429 | `Retry { after_ms: Retry-After, reason: "<status>" }` |
| 11 | 409 and (`problem_code` ∈ {`idempotency-in-progress`, `locked`} or no problem code) | `Retry { after_ms: Retry-After, reason: "conflict-in-progress" }` |
| 12 | other 4xx | `Rejected { status, code: problem_code, reason }` |
| 13 | 5xx | `Retry { after_ms: Retry-After, reason: "<status>" }` |
| 14 | anything else (1xx, > 599) | `Retry { network: true, reason: "unexpected-status" }` |

`Retry-After`: delta-seconds or IMF-fixdate, resolved against `now_ms`; invalid values are
ignored (`after_ms: None`), never an error. A `network: true` retry never counts against a
queue's `tries`; other retries do (outbox: unlimited by default; uploads: start 3, chunk 5,
complete/status 3, as offroad).

## Fixture table format (`crates/mbr-offline/fixtures/policy.json`)

```json
[
  { "name": "503 retries with Retry-After seconds",
    "attempt": { "status": 503, "retryAfter": "7", "nowMs": 0, "expect": "json",
                 "contentType": "application/problem+json" },
    "overrides": [],
    "expect": { "kind": "retry", "afterMs": 7000, "network": false, "reason": "503" } }
]
```

`attempt` omits fields at their defaults (`allowed: true`, `staleContract: false`,
`timedOut: false`, `starved: false`). The table has at least one case per row above, plus:
Retry-After as HTTP-date, invalid Retry-After, `application/vnd.x+json` accepted, `text/html`
200 → captive portal, `expect: "none"` with a 204, 409 with `code: "duplicate"` → rejected,
an override turning 404 into `Hold`, and an override reason propagated. A second array in the
same file, `"backoff"`, lists `(failures, jitter) → delayMs` cases including the cap and
`failures` > 5; `"limiter"` lists event sequences → limits (offroad: start 4, four successes →
5, one failure → 2); `"timeout"` lists `(bytes, rate) → ms` cases including `rate: null` → 300000
and 1 MiB at 3500 B/s → 300000; `"crc"` lists `"123456789"` → `cbf43926`; `"uploadId"` lists
fixed vectors.
