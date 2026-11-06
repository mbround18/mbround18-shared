//! JWT verification: a JWKS cache with bounded refresh, an RS/ES/PS-only algorithm allow-list
//! and verifiers for OIDC ID tokens and bearer access tokens.
//!
//! See `specs/006-auth/data-model.md` §2 and `contracts/verifiers.md`.

#![forbid(unsafe_code)]

mod error;
mod fetch;
mod jwks;
mod verify;

pub use error::JwtError;
pub use fetch::JwksFetch;
#[cfg(feature = "reqwest")]
pub use fetch::ReqwestFetch;
pub use jwks::{JwksCache, JwksConfig, MAX_JWKS_BYTES};
pub use verify::{ALLOWED_ALGS, IdTokenConfig, IdTokenVerifier, MAX_LEEWAY, is_allowed};
