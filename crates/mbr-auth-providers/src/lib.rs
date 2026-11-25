//! Declare a service's identity providers once and load them from the environment.
//!
//! See `specs/016-auth-provider-macros/contracts/declaration-macro.md`.

#![forbid(unsafe_code)]

mod load;
mod spec;

pub use load::{ConfigProblem, GOOGLE_ISSUER, ProviderLoadError, load, load_with_clock};
pub use spec::{
    Declaration, LoadedProvider, LoadedProviders, OidcPreset, ProviderKind, ProviderSpec, valid_id,
    validate,
};
