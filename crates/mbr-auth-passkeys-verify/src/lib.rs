//! Check a passkey approval without trusting the server that collected it.
//!
//! An [`ApprovalRecord`] says what is approved and has exactly one byte form. The passkey signs
//! the SHA-256 of those bytes as its `WebAuthn` challenge, so [`ApprovalVerifier::verify`] needs
//! only the bytes, the [`SignedAssertion`] and the public key.
//!
//! The caller still has to accept each record id once, check [`ApprovalRecord::is_expired`],
//! compare the body with what it is about to do, and stop using the keys of removed passkeys.
//!
//! See `specs/052-verifiable-approvals/spec.md`.

#![forbid(unsafe_code)]

mod assertion;
mod error;
mod record;
mod verify;

pub use assertion::SignedAssertion;
pub use error::VerifyError;
pub use record::{ApprovalRecord, MAX_RECORD_BYTES, RECORD_VERSION};
pub use verify::{ApprovalVerifier, VerifiedApproval};
