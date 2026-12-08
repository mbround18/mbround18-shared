## Purpose
Sign-up bot check. `BotCheck` is the driver trait (`challenge`, `check`, `name`); `Pow::new(bits)` is proof of work (the browser finds a decimal nonce so that `SHA-256(salt ‖ nonce)` has `bits` leading zero bits, `bits` in 8..=26) and `Off` passes everything. `verify(salt, bits, nonce)` is the bare check. `ChallengeLedger` stores issued challenges in memory: `issue()` gives `(ChallengeId, Challenge)`, `verify(Some(&id), Some(nonce))` takes the entry atomically, answers `Expired` past the TTL (default 5 min, injected `Clock`) and otherwise asks the driver, so each challenge is judged once and a replay is `Failed`. At most 10,000 entries, oldest evicted. `Verdict` is `Passed | Missing | Failed | Expired`. `botcheck_from_env()` picks the driver at runtime. Each ledger verify runs in a `botcheck.verify` span with `provider` and `verdict`, never the nonce or the id.

## When not to use
- Do not use it as the only defence for anything but sign-up or similar one-off forms; it raises the cost of bulk abuse, it does not identify people. Pair it with rate limits.
- Do not run `ChallengeLedger` behind a load balancer without sticky sign-up sessions; it is per process. Keep challenges in a shared store and call `BotCheck::check` yourself instead.
- Do not set `BOT_CHECK_PROVIDER=off` outside local development and tests.
- Do not log or trace the nonce yourself; the crate keeps it out of its own span.

## Features
None. Dependencies are `sha2`, `getrandom`, `hex`, `thiserror`, `tracing` and `mbr-testkit` (for `Clock`).

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `BOT_CHECK_PROVIDER` | `pow` | `pow` or `off`. Any other value is `BotCheckError::UnknownProvider`. `off` logs a warning. Empty counts as unset. |
| `BOT_CHECK_BITS` | `18` | Difficulty for `pow`, 8 to 26. Anything else is `BotCheckError::InvalidBits`. Ignored by `off`. |

`botcheck_from_lookup(|key| ...)` reads the same variables through a closure, for tests and config layers.

## Wiring example
```rust
use std::sync::Arc;
use std::time::Duration;
use mbr_botcheck::{BotCheck, ChallengeId, ChallengeLedger, Verdict, botcheck_from_env};

struct SignupState {
    ledger: ChallengeLedger,
}

fn build() -> Result<SignupState, mbr_botcheck::BotCheckError> {
    let check: Arc<dyn BotCheck> = botcheck_from_env()?;  // fails fast on bad config
    let ledger = ChallengeLedger::new(check)
        .with_ttl(Duration::from_secs(300))
        .with_capacity(10_000);
    Ok(SignupState { ledger })
}

/// GET /signup → JSON for the form: { id, salt, bits } or null when the check is off.
fn challenge(state: &SignupState) -> Option<(String, String, u8)> {
    state.ledger.issue().map(|(id, c)| (id.to_string(), c.salt_hex(), c.bits))
}

/// POST /signup with the id and nonce the browser sent.
fn accept(state: &SignupState, id: Option<&str>, nonce: Option<&str>) -> bool {
    let id: Option<ChallengeId> = id.and_then(|s| s.parse().ok());
    match state.ledger.verify(id.as_ref(), nonce) {
        Verdict::Passed => true,
        Verdict::Missing | Verdict::Failed | Verdict::Expired => false,
    }
}

fn main() -> Result<(), mbr_botcheck::BotCheckError> {
    let state = build()?;
    let _form = challenge(&state);
    assert!(!accept(&state, None, Some("not-a-nonce")) || state.ledger.name() == "off");
    Ok(())
}
```

## Test adapter
`ChallengeLedger::with_clock(check, FakeClock::epoch())` (from `mbr-testkit`) drives expiry without sleeping: `clock.advance(Duration::from_secs(301))` and the next `verify` is `Expired`. Use `Pow::new(8)` in tests so a brute-force solve takes a few hundred hashes, and `Off` when the check is not under test.
