# Plan: Passkey approvals another program can verify

**Spec**: [spec.md](spec.md) | **Status**: Approved

## Shape

- `crates/mbr-auth-passkeys-verify` (new): `ApprovalRecord`, `SignedAssertion`, `ApprovalVerifier`, `VerifyError`.
- `crates/mbr-auth-passkeys`: `signed_approval_start` and `signed_approval_finish`, on top of the new crate.
- `crates/mbr-auth-testkit`: `SoftAuthenticator` can sign another client-data type and claim to be framed.

## Why a new crate

- As a feature it would make today's dependencies optional, which breaks users with `default-features = false`.
- Cargo merges features: building a server and its verifier in one workspace would give the verifier the store again.

`make deps-check` fails if the crate pulls in `mbr-auth-core`, `mbr-config`, `mbr-testkit`, tokio, axum or sqlx.

## Decisions

- The key is the stored `PasskeyCredential.public_key` JSON. It has the credential id and backup eligibility.
- `webauthn-rs-core` can't be given a challenge, and its state is private. The ceremony takes its options, replaces the challenge with the record's hash, asks for user verification, and stores the record. The new crate does the checking and uses `COSEKey::verify_signature`.
- `ChallengeKind::PasskeyApproval` is reused, so there is no migration. The payloads have different required fields, so neither flow can read the other's.
- `PasskeyError` isn't `#[non_exhaustive]`, so verifier errors map to its existing codes.
- `approval_finish` and `ApprovalOutcome` stay as they are.
