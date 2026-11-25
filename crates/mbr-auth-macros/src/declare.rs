//! `#[auth_providers]` expansion.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{Fields, Item};

use crate::parse::{Entries, Entry};

const UNIT_ONLY: &str = "#[auth_providers] goes on a unit struct: `pub struct Auth;`";

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let entries: Entries = syn::parse2(attr)?;
    let item: Item = syn::parse2(item)?;
    let Item::Struct(st) = &item else {
        return Err(syn::Error::new_spanned(&item, UNIT_ONLY));
    };
    if !matches!(st.fields, Fields::Unit) || !st.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&st.fields, UNIT_ONLY));
    }
    let name = &st.ident;
    let krate = quote!(::mbr_auth_providers);
    let specs = entries.0.iter().map(|e| spec(e, &krate));
    let checks = entries.0.iter().map(|e| {
        let gate = format_ident!("__require_feature_{}", e.kind);
        quote_spanned!(e.kind.span()=> #krate::#gate!();)
    });
    Ok(quote! {
        #item

        const _: () = { #(#checks)* };

        impl #krate::Declaration for #name {
            const SPECS: &'static [#krate::ProviderSpec] = &[#(#specs),*];
        }

        impl #name {
            /// The declared providers, in declaration order.
            #[must_use]
            pub fn specs() -> &'static [#krate::ProviderSpec] {
                <Self as #krate::Declaration>::SPECS
            }

            /// Load every enabled provider from the process environment.
            ///
            /// # Errors
            /// See `mbr_auth_providers::ProviderLoadError`.
            pub async fn from_env(
                public_origin: &#krate::__private::Url,
            ) -> ::core::result::Result<#krate::LoadedProviders, #krate::ProviderLoadError> {
                #krate::load::<Self>(&#krate::__private::ProcessEnv, public_origin).await
            }

            /// Load every enabled provider from `lookup`.
            ///
            /// # Errors
            /// See `mbr_auth_providers::ProviderLoadError`.
            pub async fn from_lookup(
                lookup: &impl #krate::__private::Lookup,
                public_origin: &#krate::__private::Url,
            ) -> ::core::result::Result<#krate::LoadedProviders, #krate::ProviderLoadError> {
                #krate::load::<Self>(lookup, public_origin).await
            }
        }
    })
}

fn spec(e: &Entry, krate: &TokenStream) -> TokenStream {
    let id = &e.id;
    let display = &e.display;
    let kind = match e.kind.to_string().as_str() {
        "oidc" => {
            let preset = if e.preset.as_ref().is_some_and(|p| p == "generic") {
                quote!(Generic)
            } else {
                quote!(Keycloak)
            };
            quote!(#krate::ProviderKind::Oidc { preset: #krate::OidcPreset::#preset })
        }
        "google" => quote!(#krate::ProviderKind::Oidc { preset: #krate::OidcPreset::Google }),
        "github" => quote!(#krate::ProviderKind::GitHub),
        "discord" => quote!(#krate::ProviderKind::Discord),
        _ => quote!(#krate::ProviderKind::Passkeys),
    };
    quote! {
        #krate::ProviderSpec { id: #id, display_name: #display, kind: #kind }
    }
}
