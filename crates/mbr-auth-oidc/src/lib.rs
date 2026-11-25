//! OIDC adapter implementing `mbr_auth_core::IdentityProvider`: discovery,
//! authorization-code + PKCE login, ID-token verification, refresh and RP-initiated logout.
//!
//! The protocol is implemented directly over [`OriginLockedClient`] and `mbr-auth-jwt`'s
//! verifier, so discovery and manual-endpoint issuers share one code path and one forgery table.
//!
//! See `specs/006-auth/data-model.md` §3 and `contracts/identity-provider.md`.

#![forbid(unsafe_code)]

mod config;
mod discovery;
mod error;
mod origin_locked;
mod provider;

pub use config::{
    DEFAULT_CALLBACK_PATH, DEFAULT_LEEWAY, DEFAULT_SCOPES, Endpoints, GOOGLE_SCOPES, OidcConfig,
    OidcConfigBuilder,
};
pub use discovery::ProviderMetadata;
pub use error::OidcError;
pub use origin_locked::{HttpError, MAX_BODY_BYTES, OriginLockedClient, TIMEOUT};
pub use provider::OidcProvider;
