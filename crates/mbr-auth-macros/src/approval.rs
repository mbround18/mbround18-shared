//! `#[require_approval]`: per-route passkey approval (research R13, contracts/http-approval.md).
//!
//! The handler is renamed to `__mbr_approval_<name>` and a unit struct `<name>` takes its place,
//! implementing axum's `Handler` for the same argument list. Its `call` runs
//! `mbr_auth_axum::approval::check` (authentication, the guards' requirements, the body cap, then
//! approval) and only then delegates to the renamed handler. `post(name)` keeps working.
//!
//! Sibling `#[require_*]` guards are absorbed into the check so they run before any challenge is
//! issued: attributes still on the item are parsed and removed, and `Guard<..>` parameters an
//! outer guard already added are lifted out of the signature.

use std::time::Duration;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::{ParseStream, Parser as _};
use syn::punctuated::Punctuated;
use syn::{
    Error, FnArg, GenericArgument, Ident, ItemFn, LitInt, LitStr, Pat, PathArguments, Token, Type,
};

use crate::guard::{self, Item, Kind, Req};

const MAX_TTL: Duration = Duration::from_mins(10);
const MAX_WINDOW: Duration = Duration::from_mins(15);

/// Parsed `#[require_approval(..)]` options.
#[derive(Default)]
struct Opts {
    window: Option<Duration>,
    ttl: Option<Duration>,
    body_limit: Option<u64>,
    unbound_body: bool,
    exempt: Vec<(String, Option<String>)>,
}

/// `"90s"`, `"10m"`, `"1h"`.
fn duration(lit: &LitStr) -> syn::Result<Duration> {
    let v = lit.value();
    let v = v.trim();
    let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (n, unit) = v.split_at(split);
    let n: u64 = n
        .parse()
        .map_err(|_| Error::new(lit.span(), "expected a duration like \"90s\" or \"10m\""))?;
    let secs = match unit.trim() {
        "s" => n,
        "m" => n.saturating_mul(60),
        "h" => n.saturating_mul(3600),
        _ => {
            return Err(Error::new(
                lit.span(),
                "expected a duration like \"90s\" or \"10m\" (units: s, m, h)",
            ));
        }
    };
    Ok(Duration::from_secs(secs))
}

/// `"4MiB"`, `"512KiB"`, `"1024"`.
fn bytes(lit: &LitStr) -> syn::Result<u64> {
    let v = lit.value();
    let v = v.trim();
    let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (n, unit) = v.split_at(split);
    let n: u64 = n
        .parse()
        .map_err(|_| Error::new(lit.span(), "expected a size like \"512KiB\" or \"4MiB\""))?;
    let mul = match unit.trim() {
        "" | "B" => 1,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        _ => {
            return Err(Error::new(
                lit.span(),
                "expected a size like \"512KiB\" or \"4MiB\" (units: B, KiB, MiB)",
            ));
        }
    };
    Ok(n.saturating_mul(mul))
}

fn parse_opts(input: ParseStream<'_>) -> syn::Result<Opts> {
    let mut opts = Opts::default();
    while !input.is_empty() {
        let key: Ident = input.parse()?;
        match key.to_string().as_str() {
            "window" | "ttl" => {
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                let d = duration(&lit)?;
                let (max, what) = if key == "window" {
                    (MAX_WINDOW, "window must be between 1s and 15m")
                } else {
                    (MAX_TTL, "ttl must be between 1s and 10m")
                };
                if d.is_zero() || d > max {
                    return Err(Error::new(lit.span(), what));
                }
                if key == "window" {
                    opts.window = Some(d);
                } else {
                    opts.ttl = Some(d);
                }
            }
            "body_limit" => {
                input.parse::<Token![=]>()?;
                let n = if input.peek(LitInt) {
                    let lit: LitInt = input.parse()?;
                    lit.base10_parse::<u64>()?
                } else {
                    bytes(&input.parse::<LitStr>()?)?
                };
                if n == 0 {
                    return Err(Error::new(key.span(), "body_limit must be at least 1 byte"));
                }
                opts.body_limit = Some(n);
            }
            "unbound_body" => opts.unbound_body = true,
            "exempt_bearer" => {
                let content;
                syn::parenthesized!(content in input);
                for item in Punctuated::<Item, Token![,]>::parse_terminated(&content)? {
                    match item.0 {
                        Req::Role { name, client } => opts.exempt.push((name, client)),
                        _ => {
                            return Err(Error::new(
                                key.span(),
                                "exempt_bearer takes roles: `exempt_bearer(role(\"automation\"))`",
                            ));
                        }
                    }
                }
            }
            _ => {
                return Err(Error::new(
                    key.span(),
                    "unknown option: expected `window`, `ttl`, `body_limit`, `unbound_body` or `exempt_bearer(..)`",
                ));
            }
        }
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(opts)
}

impl Opts {
    fn spec(&self) -> TokenStream {
        let a = quote!(::mbr_auth_axum::__private::approval);
        let mut spec = self.window.map_or_else(
            || quote!(#a::ApprovalSpec::per_request()),
            |w| {
                let s = w.as_secs();
                quote!(#a::ApprovalSpec::window(::std::time::Duration::from_secs(#s)))
            },
        );
        if let Some(t) = self.ttl {
            let s = t.as_secs();
            spec = quote!(#spec.with_ttl(::std::time::Duration::from_secs(#s)));
        }
        if let Some(n) = self.body_limit {
            let n = usize::try_from(n).unwrap_or(usize::MAX);
            spec = quote!(#spec.with_body_limit(#n));
        }
        if self.unbound_body {
            spec = quote!(#spec.with_unbound_body());
        }
        for (name, client) in &self.exempt {
            let role = client.as_ref().map_or_else(
                || quote!(::mbr_auth_axum::__private::ScopedRole::provider(#name)),
                |c| quote!(::mbr_auth_axum::__private::ScopedRole::resource(#c, #name)),
            );
            spec = quote!(#spec.exempt_bearer(#role));
        }
        spec
    }

    const fn mode(&self) -> &'static str {
        if self.window.is_some() {
            "window"
        } else {
            "request"
        }
    }
}

fn guard_kind(attr: &syn::Attribute) -> Option<Kind> {
    match attr.path().segments.last()?.ident.to_string().as_str() {
        "require_role" => Some(Kind::Role),
        "require_group" => Some(Kind::Group),
        "require_any" => Some(Kind::Any),
        "require_all" => Some(Kind::All),
        _ => None,
    }
}

/// `_: ::mbr_auth_axum::Guard<M>` as an outer `#[require_*]` writes it; returns `M`.
fn macro_guard(arg: &FnArg) -> Option<Type> {
    let FnArg::Typed(pt) = arg else { return None };
    if !matches!(*pt.pat, Pat::Wild(_)) {
        return None;
    }
    let Type::Path(tp) = &*pt.ty else { return None };
    let segs: Vec<_> = tp.path.segments.iter().collect();
    if tp.path.leading_colon.is_none()
        || segs.len() != 2
        || segs[0].ident != "mbr_auth_axum"
        || segs[1].ident != "Guard"
    {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &segs[1].arguments else {
        return None;
    };
    match args.args.first() {
        Some(GenericArgument::Type(t)) if args.args.len() == 1 => Some(t.clone()),
        _ => None,
    }
}

/// Reject handlers the generated `Handler` impl cannot express.
fn check_signature(sig: &syn::Signature) -> syn::Result<()> {
    if sig.asyncness.is_none() {
        return Err(Error::new_spanned(
            sig.fn_token,
            "#[require_approval] applies to `async fn` handlers",
        ));
    }
    if let Some(FnArg::Receiver(r)) = sig.inputs.first() {
        return Err(Error::new_spanned(
            r,
            "#[require_approval] does not apply to methods",
        ));
    }
    if !sig.generics.params.is_empty() || sig.generics.where_clause.is_some() {
        return Err(Error::new_spanned(
            &sig.generics,
            "#[require_approval] does not apply to generic handlers",
        ));
    }
    if let Some(FnArg::Typed(pt)) = sig
        .inputs
        .iter()
        .find(|a| matches!(a, FnArg::Typed(pt) if matches!(*pt.ty, Type::ImplTrait(_))))
    {
        return Err(Error::new_spanned(
            &pt.ty,
            "#[require_approval] does not apply to generic handlers",
        ));
    }

    Ok(())
}

/// Remove sibling `#[require_*]` guards from `func` and return their requirements.
fn absorb_guards(func: &mut ItemFn) -> syn::Result<Vec<TokenStream>> {
    // Absorb sibling guards: attributes not yet expanded, then parameters already added.
    let mut reqs = Vec::new();
    let mut kept = Vec::new();
    for a in std::mem::take(&mut func.attrs) {
        if let Some(kind) = guard_kind(&a) {
            let tokens = match &a.meta {
                syn::Meta::List(l) => l.tokens.clone(),
                _ => TokenStream::new(),
            };
            reqs.push(guard::parse_attr(kind, tokens)?.tokens());
        } else {
            kept.push(a);
        }
    }
    func.attrs = kept;
    let mut inputs = Punctuated::<FnArg, Token![,]>::new();
    for arg in std::mem::take(&mut func.sig.inputs) {
        if let Some(marker) = macro_guard(&arg) {
            reqs.push(quote! {
                ::std::clone::Clone::clone(
                    <#marker as ::mbr_auth_axum::RequirementMarker>::requirement()
                )
            });
        } else {
            inputs.push(arg);
        }
    }
    func.sig.inputs = inputs;

    Ok(reqs)
}

/// `Option<&'static Requirement>` for the absorbed guards, combined with `All`.
fn requirement_tokens(reqs: &[TokenStream]) -> TokenStream {
    let p = quote!(::mbr_auth_axum::__private);
    if reqs.is_empty() {
        quote!(::core::option::Option::None)
    } else {
        quote! {{
            static REQUIREMENT: ::std::sync::LazyLock<#p::Requirement> =
                ::std::sync::LazyLock::new(|| {
                    let mut all: ::std::vec::Vec<#p::Requirement> = ::std::vec![#(#reqs),*];
                    if all.len() == 1 { all.remove(0) } else { #p::Requirement::All(all) }
                });
            ::core::option::Option::Some(&*REQUIREMENT)
        }}
    }
}

/// Expand `#[require_approval(..)]` on `item`.
pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let opts = parse_opts.parse2(attr)?;
    let mut func: ItemFn = syn::parse2(item)?;
    check_signature(&func.sig)?;
    let reqs = absorb_guards(&mut func)?;

    let name = func.sig.ident.clone();
    let inner = format_ident!("__mbr_approval_{}", name);
    func.sig.ident = inner.clone();
    let vis = func.vis.clone();
    let types: Vec<Type> = func
        .sig
        .inputs
        .iter()
        .filter_map(|a| match a {
            FnArg::Typed(pt) => Some((*pt.ty).clone()),
            FnArg::Receiver(_) => None,
        })
        .collect();

    let p = quote!(::mbr_auth_axum::__private);
    let ax = quote!(#p::axum);
    let (tuple, bounds) = match types.split_last() {
        None => (quote!(((),)), quote!()),
        Some((last, rest)) => (
            quote!((__M, #(#rest,)* #last,)),
            quote! {
                #(#rest: #ax::extract::FromRequestParts<__S> + ::core::marker::Send,)*
                #last: #ax::extract::FromRequest<__S, __M> + ::core::marker::Send,
                __M: ::core::marker::Send + 'static,
            },
        ),
    };
    let generics = if types.is_empty() {
        quote!(<__S>)
    } else {
        quote!(<__M, __S>)
    };
    let requirement = requirement_tokens(&reqs);
    let spec = opts.spec();
    let mode = opts.mode();
    let handler = name.to_string();
    Ok(quote! {
        #func

        #[derive(::core::clone::Clone, ::core::marker::Copy)]
        #[allow(non_camel_case_types)]
        #vis struct #name;

        impl #name {
            const __MBR_LABEL: &'static str = ::core::concat!(::core::module_path!(), "::", #handler);

            fn __mbr_spec() -> &'static #p::approval::ApprovalSpec {
                static SPEC: ::std::sync::LazyLock<#p::approval::ApprovalSpec> =
                    ::std::sync::LazyLock::new(|| #spec);
                &SPEC
            }

            fn __mbr_requirement_opt() -> ::core::option::Option<&'static #p::Requirement> {
                #requirement
            }
        }

        #p::inventory::submit! {
            #p::AuditEntry {
                handler: #name::__MBR_LABEL,
                requirement: #name::__mbr_requirement_opt,
                approval: ::core::option::Option::Some(#mode),
            }
        }

        impl #generics #ax::handler::Handler<#tuple, __S> for #name
        where
            #bounds
            #p::AuthState: #ax::extract::FromRef<__S>,
            __S: ::core::clone::Clone + ::core::marker::Send + ::core::marker::Sync + 'static,
        {
            type Future = ::core::pin::Pin<::std::boxed::Box<
                dyn ::core::future::Future<Output = #ax::response::Response> + ::core::marker::Send,
            >>;

            fn call(self, req: #ax::extract::Request, state: __S) -> Self::Future {
                ::std::boxed::Box::pin(async move {
                    let auth = <#p::AuthState as #ax::extract::FromRef<__S>>::from_ref(&state);
                    match #p::approval::check(
                        &auth,
                        Self::__mbr_spec(),
                        Self::__mbr_requirement_opt(),
                        Self::__MBR_LABEL,
                        req,
                    )
                    .await
                    {
                        ::core::result::Result::Ok(req) => {
                            #ax::handler::Handler::<#tuple, __S>::call(#inner, req, state).await
                        }
                        ::core::result::Result::Err(response) => response,
                    }
                })
            }
        }
    })
}
