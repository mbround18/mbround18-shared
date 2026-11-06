## Purpose
Envelope encryption at rest (MS1): XChaCha20-Poly1305 with AAD bound to table, row and tenant, versioned master keys. Implementation in progress (feature 007).

## When not to use
- Do not depend on this crate until its section of `docs/guides/storage.md` exists; the API is still landing.

## Features
- `legacy`: Decrypt the pre-MS1 finops, fathom and viki formats during migration.
- `unbound-aad`: `seal_unbound` / `open_unbound` for values that have no row binding (discouraged).
- `testkit`: `FakeKeyring` and deterministic nonces for tests.

## Environment
None yet.

## Wiring example
```rust
// use mbr_seal::*;  (see specs/007-storage/quickstart.md)
```

## Test adapter
See `mbr-store-testkit` conformance suites once implemented.
