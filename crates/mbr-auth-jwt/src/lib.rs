//! JWT verification: a JWKS cache with bounded refresh, an RS/ES/PS-only algorithm allow-list
//! and verifiers for OIDC ID tokens and bearer access tokens.
//!
//! See `specs/006-auth/data-model.md` §2 and `contracts/verifiers.md`.

#![forbid(unsafe_code)]

mod access_token;
mod error;
mod fetch;
mod health;
mod jwks;
pub mod sign;
mod verify;

pub use access_token::{AccessClaims, AccessTokenConfig, AccessTokenVerifier};
pub use error::JwtError;
pub use fetch::JwksFetch;
#[cfg(feature = "reqwest")]
pub use fetch::ReqwestFetch;
pub use health::JwksHealth;
pub use jwks::{JwksCache, JwksConfig, JwksStats, MAX_JWKS_BYTES};
pub use verify::{ALLOWED_ALGS, IdTokenConfig, IdTokenVerifier, MAX_LEEWAY, is_allowed};
