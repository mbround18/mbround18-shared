## Purpose
Deterministic fakes for the two things production code must never reach for directly: time (`Clock`: `now() -> SystemTime`, `instant() -> Instant`) and randomness (`RandomSource`: `fill_bytes`, plus `RandomSourceExt::{u64, bytes::<N>}`). `SystemClock` and `OsRandom` are the production implementations; `FakeClock` (`epoch()`, `new(t)`, `advance(d)`, `set(t)`; clones share state) and `FakeRandom::from_seed(u64)` (ChaCha12, reproducible) are the test doubles. No async runtime dependency, so it works from any test including `wasm32` contract crates.

## When not to use
- Do not add it under `[dependencies]`; it is a `[dev-dependencies]` crate. Production code depends only on the `Clock`/`RandomSource` traits through the crate that defines its ports, or takes `impl Clock` generically.
- Do not use `FakeRandom` to generate real keys or tokens; its output is public by construction.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| none | | Fakes are configured in code. |

## Wiring example
```rust
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use mbr_testkit::{Clock, FakeClock};

struct TokenIssuer<C: Clock> { clock: C, ttl: Duration }
impl<C: Clock> TokenIssuer<C> {
    fn expires_at(&self) -> SystemTime { self.clock.now() + self.ttl }
}

let clock = FakeClock::epoch();
let issuer = TokenIssuer { clock: clock.clone(), ttl: Duration::from_secs(60) };
assert_eq!(issuer.expires_at(), UNIX_EPOCH + Duration::from_secs(60));
clock.advance(Duration::from_secs(30));                 // no sleep, no wall clock
assert_eq!(issuer.expires_at(), UNIX_EPOCH + Duration::from_secs(90));
```
At wiring time the service passes `SystemClock` / `OsRandom`; `Arc<dyn Clock>` and `Box<dyn RandomSource>` implement the traits too.

## Test adapter
This crate is the test adapter. `FakeClock::epoch()` starts at the Unix epoch; `advance` moves both `now()` and `instant()`, `set` moves only `now()` (instants stay monotonic). `FakeRandom::from_seed(7)` yields the same byte stream on every platform (`RandomSourceExt::bytes::<8>()` → `[190, 251, 168, 106, 233, 224, 194, 7]`).
