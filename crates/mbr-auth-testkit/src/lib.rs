//! Test kit for the `mbr-auth-*` crates: a `FakeProvider`, committed signing keys, a claims
//! builder, a cookie-tracking `SessionJar` and conformance macros for store and provider
//! implementations.
//!
//! See `specs/006-auth/contracts/testkit.md`.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test kit panics on misuse and on contract violations"
)]

pub mod claims;
pub mod conformance;
pub mod fake_provider;
pub mod keys;
pub mod spans;

#[cfg(feature = "http")]
pub mod jar;
#[cfg(feature = "passkeys")]
pub mod soft_authenticator;
#[cfg(feature = "wiremock")]
pub mod wiremock_issuer;
#[cfg(feature = "wiremock")]
pub mod wiremock_oauth;

pub use claims::ClaimsBuilder;
pub use conformance::DebugDump;
pub use fake_provider::{FakeProvider, Forgery, StagedError};
pub use keys::{TestKey, ec_test_key, github_app_test_key, rsa_alt_test_key, rsa_test_key};
pub use mbr_testkit::*;
pub use spans::{Captured, SpanCapture, capture_spans};

#[cfg(feature = "http")]
pub use jar::SessionJar;
#[cfg(feature = "passkeys")]
pub use soft_authenticator::{SoftAuthenticator, SoftAuthenticatorOptions};
#[cfg(feature = "wiremock")]
pub use wiremock_issuer::{Flavor, MockIssuer, TokenRequest};
#[cfg(feature = "wiremock")]
pub use wiremock_oauth::start_oauth;
