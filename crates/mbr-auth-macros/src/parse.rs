//! `#[auth_providers(..)]` argument parsing and validation.

use proc_macro2::Span;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Token, parenthesized};

/// Provider kinds the attribute accepts.
pub(crate) const KINDS: &[&str] = &["oidc", "github", "discord", "google", "passkeys"];

/// One `kind(args)` entry, validated.
pub(crate) struct Entry {
    pub(crate) kind: Ident,
    pub(crate) id: String,
    pub(crate) id_span: Span,
    pub(crate) display: String,
    pub(crate) preset: Option<Ident>,
}

/// The whole attribute.
pub(crate) struct Entries(pub Vec<Entry>);

struct RawArg {
    key: Ident,
    value: RawValue,
}

enum RawValue {
    Str(LitStr),
    Ident(Ident),
}

impl Parse for RawArg {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let key: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        let value = if input.peek(LitStr) {
            RawValue::Str(input.parse()?)
        } else {
            RawValue::Ident(input.parse()?)
        };
        Ok(Self { key, value })
    }
}

impl Parse for Entry {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let kind: Ident = input.parse()?;
        let k = kind.to_string();
        if !KINDS.contains(&k.as_str()) {
            return Err(syn::Error::new(
                kind.span(),
                format!(
                    "unknown provider kind `{k}`; expected one of: {}",
                    KINDS.join(", ")
                ),
            ));
        }
        let mut id = None;
        let mut display = None;
        let mut preset = None;
        if input.peek(syn::token::Paren) {
            let content;
            parenthesized!(content in input);
            let args = Punctuated::<RawArg, Token![,]>::parse_terminated(&content)?;
            for arg in args {
                match (arg.key.to_string().as_str(), arg.value) {
                    ("name", RawValue::Str(s)) => id = Some((s.value(), s.span())),
                    ("display", RawValue::Str(s)) => display = Some(s.value()),
                    ("preset", RawValue::Ident(p)) => {
                        if k != "oidc" {
                            return Err(syn::Error::new(
                                arg.key.span(),
                                "`preset` is only valid for oidc",
                            ));
                        }
                        if p != "keycloak" && p != "generic" {
                            return Err(syn::Error::new(
                                p.span(),
                                "`preset` must be `keycloak` or `generic`",
                            ));
                        }
                        preset = Some(p);
                    }
                    ("name" | "display", RawValue::Ident(i)) => {
                        return Err(syn::Error::new(i.span(), "expected a string literal"));
                    }
                    ("preset", RawValue::Str(s)) => {
                        return Err(syn::Error::new(
                            s.span(),
                            "`preset` takes `keycloak` or `generic`, unquoted",
                        ));
                    }
                    (other, _) => {
                        return Err(syn::Error::new(
                            arg.key.span(),
                            format!("unknown argument `{other}`; expected name, display or preset"),
                        ));
                    }
                }
            }
        }
        let (id, id_span) = id.unwrap_or_else(|| (k.clone(), kind.span()));
        if !valid_id(&id) {
            return Err(syn::Error::new(
                id_span,
                "provider id must match [a-z][a-z0-9-]{0,31}",
            ));
        }
        let display = display.unwrap_or_else(|| display_name(&id));
        Ok(Self {
            kind,
            id,
            id_span,
            display,
            preset,
        })
    }
}

impl Parse for Entries {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let list = Punctuated::<Entry, Token![,]>::parse_terminated(input)?;
        if list.is_empty() {
            return Err(syn::Error::new(
                Span::call_site(),
                "declare at least one provider",
            ));
        }
        let entries: Vec<Entry> = list.into_iter().collect();
        for (i, e) in entries.iter().enumerate() {
            if entries[..i].iter().any(|seen| seen.id == e.id) {
                return Err(syn::Error::new(
                    e.id_span,
                    format!(
                        "duplicate provider id `{}`; give one a `name = \"...\"`",
                        e.id
                    ),
                ));
            }
            if e.kind == "passkeys" && entries[..i].iter().any(|seen| seen.kind == "passkeys") {
                return Err(syn::Error::new(e.kind.span(), "passkeys declared twice"));
            }
        }
        Ok(Self(entries))
    }
}

fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Known brands keep their casing; anything else is title-cased per `-` segment.
fn display_name(id: &str) -> String {
    match id {
        "keycloak" => "Keycloak".to_owned(),
        "github" => "GitHub".to_owned(),
        "discord" => "Discord".to_owned(),
        "google" => "Google".to_owned(),
        "passkeys" => "Passkey".to_owned(),
        "oidc" => "OpenID Connect".to_owned(),
        other => other
            .split('-')
            .map(|seg| {
                let mut c = seg.chars();
                c.next().map_or_else(String::new, |f| {
                    f.to_ascii_uppercase().to_string() + c.as_str()
                })
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(src: &str) -> syn::Result<Entries> {
        syn::parse_str(src)
    }

    fn err(src: &str) -> String {
        parse(src).err().unwrap().to_string()
    }

    #[test]
    fn entries_parse_with_defaults() {
        let e = parse(r#"oidc(name = "keycloak"), github, oidc(name = "my-idp", preset = generic, display = "Corp"), passkeys,"#).unwrap().0;
        let got: Vec<_> = e
            .iter()
            .map(|e| (e.kind.to_string(), e.id.as_str(), e.display.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("oidc".to_owned(), "keycloak", "Keycloak"),
                ("github".to_owned(), "github", "GitHub"),
                ("oidc".to_owned(), "my-idp", "Corp"),
                ("passkeys".to_owned(), "passkeys", "Passkey"),
            ]
        );
        assert_eq!(e[2].preset.as_ref().unwrap(), "generic");
        assert_eq!(display_name("entra-id"), "Entra Id");
    }

    #[test]
    fn errors_match_the_contract() {
        assert_eq!(
            err("okta"),
            "unknown provider kind `okta`; expected one of: oidc, github, discord, google, passkeys"
        );
        assert_eq!(
            err("github, github"),
            "duplicate provider id `github`; give one a `name = \"...\"`"
        );
        assert_eq!(
            err(r#"oidc(name = "Key Cloak")"#),
            "provider id must match [a-z][a-z0-9-]{0,31}"
        );
        assert_eq!(
            err("github(preset = keycloak)"),
            "`preset` is only valid for oidc"
        );
        assert_eq!(err(""), "declare at least one provider");
    }
}
