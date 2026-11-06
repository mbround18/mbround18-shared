//! OIDC adapter implementing `mbr_auth_core::IdentityProvider`: discovery,
//! authorization-code + PKCE login, ID-token verification, refresh and RP-initiated logout.
//!
//! See `specs/006-auth/data-model.md` §3.

#![forbid(unsafe_code)]
