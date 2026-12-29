## Purpose
WebAuthn / passkey ceremonies over the `mbr-auth-core` store ports: `Ceremonies::{register_start, register_finish, login_start, login_finish, list, rename, delete, regenerate_recovery_codes, consume_recovery_code}` with user verification **required**, resident keys required, sign-counter regression → `credential_cloned` flag, challenges with a 5 min TTL in a `ChallengeStore`, the last credential undeletable, and ten single-use recovery codes stored hashed. `PasskeyConfig::from_env` reads the `PASSKEY_*` table; `mbr-auth-axum` (feature `passkeys`) exposes the ceremonies as routes. `signed_approval_start` / `signed_approval_finish` have the passkey sign an `ApprovalRecord` itself, so another program can check it with `mbr-auth-passkeys-verify` (re-exported as `verify`).

## When not to use
- Do not use as the only factor when the deployment has no account-recovery story; recovery codes are generated at first registration and must be shown once.
- Do not call `webauthn-rs` directly beside it; the `Ceremonies` type owns the challenge, store and counter rules the conformance suite checks.
- Do not set `rp_id` to a public suffix or a different registrable domain from `rp_origin`; the builder rejects it.
- Do not reach for `danger_user_verification_preferred` for convenience; see Environment.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `PASSKEY_RP_ID` | host of `PUBLIC_ORIGIN` | Relying-party id; must be the origin host or a registrable parent |
| `PASSKEY_RP_NAME` | host of `PUBLIC_ORIGIN` | Name shown by the authenticator |
| `PASSKEY_CHALLENGE_TTL_SECS` | `300` | Lifetime of start→finish challenges |
| `PASSKEY_DANGER_UV_PREFERRED` | `false` | Downgrades user verification from `required` to `preferred`: a stolen passkey on an unlocked security key signs in without PIN or biometric. Only for kiosks that cannot verify users. |

## Wiring example
```rust
use std::sync::Arc;
use mbr_auth_core::MemoryAuthStore;
use mbr_auth_passkeys::{Ceremonies, PasskeyConfig};
use mbr_testkit::{Clock, OsRandom, SystemClock};
use url::Url;

fn ceremonies(lookup: &impl mbr_config::Lookup, origin: &Url) -> Result<Ceremonies, mbr_auth_passkeys::PasskeyError> {
    let cfg = PasskeyConfig::from_env(lookup, origin)?;     // or PasskeyConfig::builder(origin).rp_name("Fathom").finish()?
    let store = Arc::new(MemoryAuthStore::new());            // PasskeyStore + ChallengeStore + RecoveryCodeStore
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    Ok(Ceremonies::new(cfg, store, clock, Arc::new(OsRandom)))
}
// axum: AuthState::builder(origin).provider(p).store_with_passkeys(store).passkeys(cfg).finish()?
// then POST /auth/passkeys/register/start → navigator.credentials.create(options) → .../finish
```
`RegistrationOutcome` carries the fresh `RecoveryCodes` on a user's first credential only; `LoginOutcome` is the `Identity` to issue a session for; `login_start(true)` returns conditional-UI options for autofill.

## Test adapter
`mbr_auth_testkit::SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(7))` (feature `passkeys`) is a software P-256 authenticator: `register(&rp_origin, &creation_challenge)` / `authenticate(&rp_origin, &request_challenge)` answer the ceremonies, `clone_authenticator()` replays a cloned counter, and the options `user_verification: false` / `counter: false` produce an unverified assertion or a counter-less key. `passkey_store_conformance!(name, factory)` checks any `PasskeyStore` + `RecoveryCodeStore`; `tests/ceremonies.rs` is the reference for the clone and last-credential rules.
