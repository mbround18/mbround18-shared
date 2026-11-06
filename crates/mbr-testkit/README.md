# mbr-testkit

Deterministic `Clock` and `RandomSource` fakes. Test-only: add under `[dev-dependencies]`.

```toml
[dev-dependencies]
mbr-testkit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

```rust
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use mbr_testkit::{Clock, FakeClock};

struct TokenIssuer<C: Clock> { clock: C, ttl: Duration }
impl<C: Clock> TokenIssuer<C> {
    fn expires_at(&self) -> SystemTime { self.clock.now() + self.ttl }
}

let clock = FakeClock::epoch();
let issuer = TokenIssuer { clock: clock.clone(), ttl: Duration::from_secs(60) };
clock.advance(Duration::from_secs(30));
assert_eq!(issuer.expires_at(), UNIX_EPOCH + Duration::from_secs(90));
```

Production code takes `impl Clock` / `impl RandomSource` and is handed `SystemClock` /
`OsRandom` at wiring time. No async runtime dependency, so it works in `wasm32` contract crates.
