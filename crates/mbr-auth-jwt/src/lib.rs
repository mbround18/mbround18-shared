//! JWT verification: a JWKS cache with bounded refresh, an RS/ES/PS-only algorithm allow-list
//! and a `Verifier` that turns a bearer token into a `VerifiedIdentity`.
//!
//! See `specs/006-auth/data-model.md` §2 and `contracts/verifiers.md`.

#![forbid(unsafe_code)]

mod error;
mod fetch;

pub use error::JwtError;
pub use fetch::JwksFetch;
