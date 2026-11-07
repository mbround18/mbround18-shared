## Purpose
The pure offline-sync policy core, shared by the server crates and, compiled to WASM, by `@mbround18/offline` in the browser. Nothing here does IO, reads a clock or draws randomness: callers pass `now_ms` and a `jitter` in `[0, 1)`, so the server, the browser and the tests get the same answer from the same inputs (`fixtures/policy.json` pins it for all three). `Policy::classify(&Attempt)` turns one HTTP attempt (`status`, where `None` is a network error; `Retry-After`; problem code; content type; what the caller `Expect`ed; timeout; starvation) into a `SendOutcome`: `Done`, `Retry { after_ms, network, reason }`, `Hold { reason: HoldReason, detail }` (`Unauthenticated`, `Forbidden`, `NotAllowed`, `StaleContract`, `Policy`) or `Rejected { status, code, reason }`. `Policy::builder().override_status(status, OverrideOutcome, reason).backoff(..).build()` changes the verdict for a status. `Policy::retry_delay_ms` honours `Retry-After` (capped at `MAX_RETRY_DELAY_MS`, one hour), else `Backoff` (500 ms base, 15 s cap, full jitter). `Limiter` is AIMD parallelism (`LimiterConfig { start: 4, min: 1, max: 6 }`: `limit` successes in a row add one, a failure halves it). `Meter` measures throughput over a window. `TimeoutRule` sizes a chunk's timeout from the measured rate (floor 3.5 kB/s, slack 4, 30 s–300 s) and reports `starved`. `ChunkPlan`, `Crc32`/`crc32_hex`, `upload_id(key, size, modified_ms, chunk_size)` and `UploadStatus`/`UploadState` (`Receiving`, `Storing`, `Done`, `Failed`) describe the resumable upload protocol `mbr-resumable` serves. Errors are `OfflineError`.

## When not to use
- Do not use it to send anything: it only decides. The browser side is `@mbround18/offline`; the upload server is `mbr-resumable`; replay safety is `mbr-idempotency`.
- Do not call it with the real clock or `rand` inside the core; pass `now_ms` and `jitter` in from the edge so tests stay deterministic.
- Do not hand-write the TypeScript wire types; they come from the `ts` feature (`tests/export_bindings.rs`), and `make bindings-check` fails on drift.

## Features
- (default): the policy, backoff, limiter, meter, timeout rule, chunk plan, CRC-32 and upload ID. No IO dependencies.
- `wasm`: wasm-bindgen exports for `@mbround18/offline` (`classify`, `retryDelayMs`, `backoffMs`, `chunkTimeoutMs`, `starved`, `chunkPlan`, `crc32`, `uploadId`, and the `Crc32`, `Limiter`, `Meter` classes). Numbers cross as `f64`. Built by `make offline-wasm`.
- `ts`: `ts_rs::TS` on the wire types; `tests/export_bindings.rs` writes `packages/offline/src/generated`.

## Environment
None.

## Wiring example
```rust
use mbr_offline::{Attempt, Expect, Limiter, LimiterConfig, Policy, SendOutcome};

let policy = Policy::default();
let attempt = Attempt {
    status: Some(503),
    retry_after: Some("7".into()),
    expect: Expect::Json,
    ..Attempt::default()
};
match policy.classify(&attempt) {
    SendOutcome::Done => {}
    outcome @ SendOutcome::Retry { .. } => {
        let wait = policy.retry_delay_ms(&outcome, 1, jitter); // jitter in [0, 1) from the caller
        schedule(wait);
    }
    SendOutcome::Hold { reason, .. } => hold_until_released(reason),
    SendOutcome::Rejected { status, reason, .. } => show_rejected(status, &reason),
}

let mut limiter = Limiter::new(LimiterConfig::default())?;
limiter.success();
let parallel = limiter.limit();
```

## Test adapter
None needed: every function is pure. Pass fixed `now_ms` and `jitter` values. `fixtures/policy.json` is the shared conformance table; `tests/fixtures.rs` runs it here and `packages/offline` runs the same file against the WASM build.
