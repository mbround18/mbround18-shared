//! CSRF decisions without HTTP types. `mbr-auth-axum` builds [`RequestParts`] from headers.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::ct::ct_eq;

/// The request headers the decision looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestParts<'a> {
    /// `Origin` header.
    pub origin: Option<&'a str>,
    /// `Sec-Fetch-Site` header.
    pub sec_fetch_site: Option<&'a str>,
    /// `x-csrf-token` header.
    pub csrf_token: Option<&'a str>,
}

/// Where the service lives and whether the double-submit token is always required.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsrfConfig {
    /// `PUBLIC_ORIGIN` (scheme + host + port).
    pub public_origin: Url,
    /// Require `x-csrf-token` on every mutation, even same-origin ones. Default `false`.
    #[serde(default)]
    pub require_token: bool,
}

impl CsrfConfig {
    /// Build from the service's public origin.
    #[must_use]
    pub const fn from_public_origin(public_origin: Url) -> Self {
        Self {
            public_origin,
            require_token: false,
        }
    }

    /// Require the token on every mutation.
    #[must_use]
    pub const fn require_token(mut self, yes: bool) -> Self {
        self.require_token = yes;
        self
    }
}

/// Why a mutation was rejected.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CsrfError {
    /// `Origin` present but not the public origin (including `null`).
    #[error("origin does not match the public origin")]
    OriginMismatch,
    /// `Sec-Fetch-Site` says the request is cross-site.
    #[error("cross-site request")]
    CrossSite,
    /// A token was required and absent.
    #[error("missing csrf token")]
    MissingToken,
    /// The token did not match the session's.
    #[error("csrf token mismatch")]
    TokenMismatch,
}

/// scheme + lowercase host + effective port, for origin comparison.
fn origin_key(url: &Url) -> Option<(String, String, u16)> {
    let host = url.host_str()?.to_ascii_lowercase();
    Some((url.scheme().to_owned(), host, url.port_or_known_default()?))
}

fn same_origin(origin: &str, public: &Url) -> bool {
    Url::parse(origin)
        .ok()
        .and_then(|o| origin_key(&o))
        .is_some_and(|k| Some(k) == origin_key(public))
}

/// Decide whether a mutating request may proceed. See `contracts/csrf.md` for the table.
///
/// # Errors
/// A [`CsrfError`] naming the first failing rule.
pub fn check_mutation(
    parts: &RequestParts<'_>,
    session_csrf: &str,
    cfg: &CsrfConfig,
) -> Result<(), CsrfError> {
    let check_token = || match parts.csrf_token {
        None => Err(CsrfError::MissingToken),
        Some(t) if ct_eq(t, session_csrf) => Ok(()),
        Some(_) => Err(CsrfError::TokenMismatch),
    };
    check_anonymous_mutation(parts, cfg)?;
    match parts.origin {
        Some(_) => {
            if cfg.require_token || parts.csrf_token.is_some() {
                check_token()?;
            }
        }
        None => check_token()?,
    }
    Ok(())
}

/// The origin-only part of [`check_mutation`], for mutations that create a session.
///
/// Passkey login and recovery-code sign-in have no session yet: a cross-site `Sec-Fetch-Site`
/// or an `Origin` that is not the service's own is rejected; a missing `Origin` is accepted
/// because there is no session token to compare against.
///
/// # Errors
/// [`CsrfError::CrossSite`] or [`CsrfError::OriginMismatch`].
pub fn check_anonymous_mutation(
    parts: &RequestParts<'_>,
    cfg: &CsrfConfig,
) -> Result<(), CsrfError> {
    if let Some("cross-site" | "same-site") = parts.sec_fetch_site.map(str::trim) {
        return Err(CsrfError::CrossSite);
    }
    match parts.origin {
        Some(origin) if !same_origin(origin, &cfg.public_origin) => Err(CsrfError::OriginMismatch),
        _ => Ok(()),
    }
}

/// Maximum accepted `return_to` length.
const MAX_RETURN_PATH: usize = 2048;

/// Return `input` if it is a same-origin absolute path, else `"/"`.
#[must_use]
pub fn safe_return_path(input: &str) -> String {
    if is_safe_return_path(input) {
        input.to_owned()
    } else {
        "/".to_owned()
    }
}

fn is_safe_return_path(input: &str) -> bool {
    if input.is_empty() || input.len() > MAX_RETURN_PATH {
        return false;
    }
    if !input.starts_with('/') || input.starts_with("//") {
        return false;
    }
    if input.bytes().any(|b| b == b'\\' || b.is_ascii_control()) {
        return false;
    }
    // A scheme can only appear before the first '/', and we already require a leading '/'.
    let decoded = percent_decode(input);
    !(decoded.starts_with("//") || decoded.starts_with("/\\"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
