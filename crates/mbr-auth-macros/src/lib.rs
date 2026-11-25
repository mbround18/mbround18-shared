//! Attribute macros for the `mbr-auth` family. Use them through their runtime crates:
//! `mbr_auth_providers::auth_providers` for provider declarations, and `mbr_auth_axum`'s
//! `require_role`, `require_group`, `require_any`, `require_all` and `require_approval` for
//! route guards. Expanded code refers to those crates by absolute path, so depend on them,
//! not on this crate.
//!
//! See `specs/016-auth-provider-macros/contracts/`.

#![forbid(unsafe_code)]

mod declare;
mod parse;

use proc_macro::TokenStream;

/// Declare a service's identity providers on a unit struct. See
/// `mbr_auth_providers::auth_providers` for the documentation.
#[proc_macro_attribute]
pub fn auth_providers(attr: TokenStream, item: TokenStream) -> TokenStream {
    declare::expand(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
