//! `WebAuthn` passkey ceremonies over the `mbr-auth-core` ports.
//!
//! [`Ceremonies`] drives registration and login against `webauthn-rs-core`, keeps the in-flight
//! state in the [`mbr_auth_core::ChallengeStore`], persists credentials through
//! [`mbr_auth_core::PasskeyStore`] and hands out recovery codes through
//! [`mbr_auth_core::RecoveryCodeStore`]. Transport (JSON over axum) lives in `mbr-auth-axum`.
//!
//! See `specs/006-auth/contracts/passkeys.md`.

#![forbid(unsafe_code)]

mod ceremonies;
mod config;
mod error;

pub use ceremonies::{
    ApprovalOutcome, ApprovalStart, Ceremonies, CredentialStore, Listing, LoginOutcome, LoginStart,
    RegistrationOutcome, RegistrationStart, SharedCredentialStore, SignedApprovalOutcome,
};
pub use config::{
    PASSKEY_CHALLENGE_TTL_SECS, PASSKEY_DANGER_UV_PREFERRED, PASSKEY_RP_ID, PASSKEY_RP_NAME,
    PasskeyConfig, PasskeyConfigBuilder,
};
pub use error::PasskeyError;
/// The record, assertion and verifier of approvals that another program can check.
pub use mbr_auth_passkeys_verify as verify;
/// The wire types browsers exchange (`navigator.credentials` options and responses).
pub use webauthn_rs_proto as proto;
