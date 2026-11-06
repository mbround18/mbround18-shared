//! Test kit for the `mbr-auth-*` crates: a `FakeProvider`, committed signing keys, a claims
//! builder, a cookie-tracking `SessionJar` and conformance macros for store and provider
//! implementations.
//!
//! See `specs/006-auth/contracts/testkit.md`.

#![forbid(unsafe_code)]
