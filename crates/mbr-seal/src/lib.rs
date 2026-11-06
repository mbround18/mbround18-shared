//! Envelope encryption at rest (MS1): `XChaCha20-Poly1305` with AAD bound to table, row and tenant, versioned master keys.
//!
//! Part of feature 007 (storage); see `specs/007-storage/spec.md`.
#![forbid(unsafe_code)]
