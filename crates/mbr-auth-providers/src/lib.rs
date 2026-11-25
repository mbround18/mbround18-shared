//! Declare a service's identity providers once and load them from the environment.
//!
//! See `specs/016-auth-provider-macros/contracts/declaration-macro.md`.

#![forbid(unsafe_code)]

mod spec;

pub use spec::{
    Declaration, LoadedProvider, LoadedProviders, OidcPreset, ProviderKind, ProviderSpec, valid_id,
    validate,
};
