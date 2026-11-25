//! `#[require_role]`, `#[require_group]`, `#[require_any]` and `#[require_all]`.
//!
//! Each attribute generates a marker type that implements `mbr_auth_axum::RequirementMarker`,
//! submits an audit entry, and prepends `_: mbr_auth_axum::Guard<Marker>` to the handler's
//! parameters. The body is unchanged. See `specs/016-auth-provider-macros/contracts/guard-macros.md`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream, Parser as _};
use syn::punctuated::Punctuated;
use syn::{Error, FnArg, Ident, ItemFn, LitStr, Token, parse_quote};

/// A parsed requirement.
pub(crate) enum Req {
    Role {
        name: String,
        client: Option<String>,
    },
    Group {
        path: String,
        exact: bool,
    },
    Any(Vec<Self>),
    All(Vec<Self>),
}

impl Req {
    pub(crate) fn tokens(&self) -> TokenStream {
        let p = quote!(::mbr_auth_axum::__private);
        match self {
            Self::Role { name, client: None } => quote!(#p::Requirement::role(#name)),
            Self::Role {
                name,
                client: Some(c),
            } => quote!(#p::Requirement::client_role(#c, #name)),
            Self::Group { path, exact: false } => quote!(#p::Requirement::group(#p::group(#path))),
            Self::Group { path, exact: true } => {
                quote!(#p::Requirement::group_exact(#p::group(#path)))
            }
            Self::Any(c) => {
                let c = c.iter().map(Self::tokens);
                quote!(#p::Requirement::Any(::std::vec![#(#c),*]))
            }
            Self::All(c) => {
                let c = c.iter().map(Self::tokens);
                quote!(#p::Requirement::All(::std::vec![#(#c),*]))
            }
        }
    }
}

fn non_empty(lit: &LitStr, what: &str) -> syn::Result<String> {
    let v = lit.value();
    if v.trim().is_empty() {
        return Err(Error::new(lit.span(), format!("{what} must not be empty")));
    }
    Ok(v)
}

/// The same normalization as `mbr_auth_core::GroupPath::parse`, checked at compile time.
fn group_path(lit: &LitStr) -> syn::Result<String> {
    let raw = lit.value();
    let mut out = String::new();
    for seg in raw.split('/').filter(|s| !s.is_empty()) {
        if seg.trim().is_empty() {
            return Err(Error::new(lit.span(), "group path has a blank segment"));
        }
        out.push('/');
        out.push_str(seg);
    }
    if out.is_empty() {
        return Err(Error::new(
            lit.span(),
            "group path must have at least one segment, e.g. \"/ops\"",
        ));
    }
    Ok(out)
}

/// `"name"`, `realm = "name"` or `client = "c", role = "r"`.
fn parse_role(input: ParseStream<'_>) -> syn::Result<Req> {
    if input.peek(LitStr) {
        let lit: LitStr = input.parse()?;
        let name = non_empty(&lit, "role name")?;
        return Ok(Req::Role { name, client: None });
    }
    let key: Ident = input.parse()?;
    input.parse::<Token![=]>()?;
    let lit: LitStr = input.parse()?;
    match key.to_string().as_str() {
        "realm" => Ok(Req::Role {
            name: non_empty(&lit, "role name")?,
            client: None,
        }),
        "client" => {
            let client = non_empty(&lit, "client id")?;
            input.parse::<Token![,]>()?;
            let role: Ident = input.parse()?;
            if role != "role" {
                return Err(Error::new(role.span(), "expected `role = \"...\"`"));
            }
            input.parse::<Token![=]>()?;
            let lit: LitStr = input.parse()?;
            Ok(Req::Role {
                name: non_empty(&lit, "role name")?,
                client: Some(client),
            })
        }
        _ => Err(Error::new(
            key.span(),
            "expected a role name, `realm = \"...\"` or `client = \"...\", role = \"...\"`",
        )),
    }
}

/// `"/path"` or `"/path", exact`.
fn parse_group(input: ParseStream<'_>) -> syn::Result<Req> {
    let lit: LitStr = input.parse()?;
    let path = group_path(&lit)?;
    let exact = if input.is_empty() {
        false
    } else {
        input.parse::<Token![,]>()?;
        let flag: Ident = input.parse()?;
        if flag != "exact" {
            return Err(Error::new(flag.span(), "expected `exact`"));
        }
        true
    };
    Ok(Req::Group { path, exact })
}

fn finish(input: ParseStream<'_>, req: Req) -> syn::Result<Req> {
    if !input.is_empty() {
        return Err(input.error("unexpected tokens"));
    }
    Ok(req)
}

/// One item of an `any`/`all` list: `role(..)`, `group(..)`, `any(..)` or `all(..)`.
pub(crate) struct Item(pub(crate) Req);

impl Parse for Item {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let kind: Ident = input.parse()?;
        let content;
        syn::parenthesized!(content in input);
        let req = match kind.to_string().as_str() {
            "role" => finish(&content, parse_role(&content)?)?,
            "group" => finish(&content, parse_group(&content)?)?,
            "any" => Req::Any(parse_list(&content, kind.span())?),
            "all" => Req::All(parse_list(&content, kind.span())?),
            _ => {
                return Err(Error::new(
                    kind.span(),
                    "expected `role(..)`, `group(..)`, `any(..)` or `all(..)`",
                ));
            }
        };
        Ok(Self(req))
    }
}

fn parse_list(input: ParseStream<'_>, span: Span) -> syn::Result<Vec<Req>> {
    let items = Punctuated::<Item, Token![,]>::parse_terminated(input)?;
    if items.is_empty() {
        return Err(Error::new(
            span,
            "`any`/`all` needs at least one requirement",
        ));
    }
    Ok(items.into_iter().map(|i| i.0).collect())
}

/// Which attribute is being expanded.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Role,
    Group,
    Any,
    All,
}

pub(crate) fn parse_attr(kind: Kind, attr: TokenStream) -> syn::Result<Req> {
    let span = Span::call_site();
    let parser = move |input: ParseStream<'_>| match kind {
        Kind::Role => finish(input, parse_role(input)?),
        Kind::Group => finish(input, parse_group(input)?),
        Kind::Any => Ok(Req::Any(parse_list(input, span)?)),
        Kind::All => Ok(Req::All(parse_list(input, span)?)),
    };
    parser.parse2(attr)
}

const GUARD_ATTRS: &[&str] = &[
    "require_role",
    "require_group",
    "require_any",
    "require_all",
    "require_approval",
];

/// Expand one guard attribute on `item`.
pub(crate) fn expand(kind: Kind, attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let req = parse_attr(kind, attr)?;
    let mut func: ItemFn = syn::parse2(item)?;
    if func.sig.asyncness.is_none() {
        return Err(Error::new_spanned(
            func.sig.fn_token,
            "route guards apply to `async fn` handlers",
        ));
    }
    if let Some(FnArg::Receiver(r)) = func.sig.inputs.first() {
        return Err(Error::new_spanned(
            r,
            "route guards do not apply to methods",
        ));
    }
    // Distinct per stacked attribute: how many guard attributes are still to expand.
    let remaining = func
        .attrs
        .iter()
        .filter(|a| {
            a.path()
                .segments
                .last()
                .is_some_and(|s| GUARD_ATTRS.contains(&s.ident.to_string().as_str()))
        })
        .count();
    let fn_name = &func.sig.ident;
    let marker = format_ident!("__mbr_req_{}_{}", fn_name, remaining);
    let vis = &func.vis;
    let build = req.tokens();
    let p = quote!(::mbr_auth_axum::__private);
    func.sig
        .inputs
        .insert(0, parse_quote!(_: ::mbr_auth_axum::Guard<#marker>));
    let handler = fn_name.to_string();
    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #vis struct #marker;

        impl ::mbr_auth_axum::RequirementMarker for #marker {
            fn requirement() -> &'static #p::Requirement {
                static REQUIREMENT: ::std::sync::LazyLock<#p::Requirement> =
                    ::std::sync::LazyLock::new(|| #build);
                &REQUIREMENT
            }
        }

        #p::inventory::submit! {
            #p::AuditEntry {
                handler: ::core::concat!(::core::module_path!(), "::", #handler),
                requirement: || ::core::option::Option::Some(
                    <#marker as ::mbr_auth_axum::RequirementMarker>::requirement(),
                ),
                approval: ::core::option::Option::None,
            }
        }

        #func
    })
}
