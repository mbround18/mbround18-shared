## Purpose
Verify a passkey approval with only the record, the assertion and the public key: `ApprovalRecord` (context, unique id, expiry, JSON body; one canonical byte form, whose SHA-256 is the WebAuthn challenge), `SignedAssertion` (serializes to base64url JSON) and `ApprovalVerifier::verify`, which returns a `VerifiedApproval` or a `VerifyError` with a stable `code()`. For a program that doesn't trust the server that collected the approval. User verification is always required, the origin must match exactly, and assertions made in another site's frame are refused.

## When not to use
- To guard a route of the server itself, use `#[require_approval]` from `mbr-auth-axum`.
- To start and finish the approval on the server, use `signed_approval_start` and `signed_approval_finish` from `mbr-auth-passkeys`, which run this verifier too.
- Not for sign-in assertions: their challenge is random.
- `verify` doesn't check the expiry, reuse of the record's id, the body, removed passkeys or the signature counter. Do those yourself.
- Don't take the public key from the server along with the approval; store it when the passkey is enrolled.

## Features
None.

## Environment
None.

## Wiring example
```rust
use mbr_auth_passkeys_verify::{ApprovalVerifier, SignedAssertion};

// `record` and `assertion` come from the server; `key` is the `PasskeyCredential::public_key` stored at enrolment.
let verifier = ApprovalVerifier::new("myapp.approval", "app.example", &"https://app.example".parse()?)?;
let assertion: SignedAssertion = serde_json::from_str(&assertion_json)?;
let approved = verifier.verify(record_json.as_bytes(), &assertion, &key)?;
if approved.record.is_expired(SystemTime::now()) || !pending.remove(approved.record.id()) {
    return Err(Refused); // expired, used before, or never asked for
}
run(approved.record.body())?;
```

## Test adapter
`mbr_auth_testkit::SoftAuthenticator` (feature `passkeys`) signs the challenges; `set_user_verification`, `set_assertion_type`, `set_cross_origin` and `set_top_origin` make assertions that must be refused. `tests/verify.rs` shows how to set one up.
