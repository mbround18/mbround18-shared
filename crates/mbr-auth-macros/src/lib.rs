//! Attribute macros for the `mbr-auth` family. Use them through their runtime crates:
//! `mbr_auth_providers::auth_providers` for provider declarations, and `mbr_auth_axum`'s
//! `require_role`, `require_group`, `require_any`, `require_all` and `require_approval` for
//! route guards. Expanded code refers to those crates by absolute path, so depend on them,
//! not on this crate.
//!
//! See `specs/016-auth-provider-macros/contracts/`.

#![forbid(unsafe_code)]

mod approval;
mod declare;
mod guard;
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

fn guard(kind: guard::Kind, attr: TokenStream, item: TokenStream) -> TokenStream {
    guard::expand(kind, attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Require a role. See `mbr_auth_axum::require_role`.
#[proc_macro_attribute]
pub fn require_role(attr: TokenStream, item: TokenStream) -> TokenStream {
    guard(guard::Kind::Role, attr, item)
}

/// Require a group. See `mbr_auth_axum::require_group`.
#[proc_macro_attribute]
pub fn require_group(attr: TokenStream, item: TokenStream) -> TokenStream {
    guard(guard::Kind::Group, attr, item)
}

/// Require any of several requirements. See `mbr_auth_axum::require_any`.
#[proc_macro_attribute]
pub fn require_any(attr: TokenStream, item: TokenStream) -> TokenStream {
    guard(guard::Kind::Any, attr, item)
}

/// Require all of several requirements. See `mbr_auth_axum::require_all`.
#[proc_macro_attribute]
pub fn require_all(attr: TokenStream, item: TokenStream) -> TokenStream {
    guard(guard::Kind::All, attr, item)
}

/// Require passkey approval. See `mbr_auth_axum::require_approval`.
#[proc_macro_attribute]
pub fn require_approval(attr: TokenStream, item: TokenStream) -> TokenStream {
    approval::expand(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
