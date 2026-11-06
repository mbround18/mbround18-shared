//! Deterministic fakes for the two things production code must never reach for directly:
//! time ([`Clock`]) and randomness ([`RandomSource`]).
//!
//! This is a **dev-dependency crate**: production crates take `impl Clock` / `impl RandomSource`
//! (or `Arc<dyn Clock>` / `Arc<dyn RandomSource>`) and are handed [`SystemClock`] / [`OsRandom`]
//! at wiring time and [`FakeClock`] / [`FakeRandom`] in tests. The crate has no async runtime
//! dependency so it is usable from any test, including `wasm32` contract crates.
//!
//! ```
//! use std::time::{Duration, SystemTime, UNIX_EPOCH};
//! use mbr_testkit::{Clock, FakeClock};
//!
//! struct TokenIssuer<C: Clock> { clock: C, ttl: Duration }
//! impl<C: Clock> TokenIssuer<C> {
//!     fn expires_at(&self) -> SystemTime { self.clock.now() + self.ttl }
//! }
//!
//! let clock = FakeClock::epoch();
//! let issuer = TokenIssuer { clock: clock.clone(), ttl: Duration::from_secs(60) };
//! assert_eq!(issuer.expires_at(), UNIX_EPOCH + Duration::from_secs(60));
//! clock.advance(Duration::from_secs(30));
//! assert_eq!(issuer.expires_at(), UNIX_EPOCH + Duration::from_secs(90));
//! ```
//!
//! Ergonomic `unwrap`/`expect`/`panic!` are allowed here on purpose: a test helper that fails
//! must fail loudly with a readable message (`specs/003-errors-health-testkit/contracts/testkit-api.md`).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod clock;
mod random;

pub use clock::{Clock, FakeClock, SystemClock};
pub use random::{FakeRandom, OsRandom, RandomSource, RandomSourceExt};
