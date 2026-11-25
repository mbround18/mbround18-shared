//! Declare a service's identity providers once and load them from the environment.
//!
//! See `specs/016-auth-provider-macros/contracts/declaration-macro.md`.

#![forbid(unsafe_code)]

mod gates;
mod load;
mod spec;

pub use load::{ConfigProblem, GOOGLE_ISSUER, ProviderLoadError, load, load_with_clock};
pub use spec::{
    Declaration, LoadedProvider, LoadedProviders, OidcPreset, ProviderKind, ProviderSpec, valid_id,
    validate,
};

/// Declare a service's identity providers once, on a unit struct.
///
/// ```ignore
/// use mbr_auth_providers::auth_providers;
///
/// #[auth_providers(oidc(name = "keycloak"), github, passkeys)]
/// pub struct Auth;
///
/// let loaded = Auth::from_env(&public_origin).await?;
/// ```
///
/// Generates a [`Declaration`] impl plus `Auth::specs()`, `Auth::from_env(origin)` and
/// `Auth::from_lookup(lookup, origin)`. See
/// `specs/016-auth-provider-macros/contracts/declaration-macro.md` for the grammar and the
/// compile errors.
pub use mbr_auth_macros::auth_providers;

#[doc(hidden)]
pub mod __private {
    pub use mbr_config::{Lookup, ProcessEnv};
    pub use url::Url;
}
