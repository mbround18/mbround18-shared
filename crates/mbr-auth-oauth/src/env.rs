//! Shared `from_env` plumbing: prefixed lookups and the role-mapping variables.

use mbr_auth_core::{ClaimsConfig, RoleMapping};
use mbr_config::{Lookup, Resolver};
use secrecy::SecretString;
use url::Url;

use crate::OAuthError;

/// Default path appended to the public origin for the callback.
pub const DEFAULT_CALLBACK_PATH: &str = "/auth/callback";

pub(crate) struct Env<'a, L> {
    pub(crate) lookup: &'a L,
    pub(crate) prefix: &'a str,
}

impl<L: Lookup> Env<'_, L> {
    pub(crate) fn key(&self, name: &str) -> String {
        format!("{}_{name}", self.prefix)
    }

    pub(crate) fn string(&self, name: &str) -> Option<String> {
        self.lookup
            .get(&self.key(name))
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    /// Space- or comma-separated list.
    pub(crate) fn list(&self, name: &str) -> Option<Vec<String>> {
        self.string(name).map(|raw| {
            raw.split([' ', ','])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
    }

    pub(crate) fn url(&self, name: &str) -> Result<Option<Url>, OAuthError> {
        self.string(name)
            .map(|raw| Url::parse(&raw).map_err(|e| self.invalid(name, &format!("not a URL: {e}"))))
            .transpose()
    }

    pub(crate) fn bool(&self, name: &str) -> Result<Option<bool>, OAuthError> {
        self.string(name)
            .map(|raw| match raw.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(self.invalid(name, "expected true or false")),
            })
            .transpose()
    }

    pub(crate) fn required(&self, name: &str) -> Result<String, OAuthError> {
        self.string(name).ok_or_else(|| self.missing(name))
    }

    /// `<P>_<name>`, `<P>_<name>_FILE` or `<P>_<name>_BASE64`, resolved by `mbr-config`.
    pub(crate) fn secret(&self, name: &str) -> Result<SecretString, OAuthError> {
        Resolver::from_lookup(self.lookup)
            .secret_opt(&self.key(name))
            .map_err(|e| OAuthError::Config(e.to_string()))?
            .ok_or_else(|| self.missing(name))
    }

    /// `_REDIRECT_URL`, defaulting to `<public_origin>/auth/callback`.
    pub(crate) fn redirect_url(&self, public_origin: &Url) -> Result<Url, OAuthError> {
        self.url("REDIRECT_URL")?.map_or_else(
            || {
                public_origin
                    .join(DEFAULT_CALLBACK_PATH)
                    .map_err(|e| OAuthError::Config(format!("PUBLIC_ORIGIN: {e}")))
            },
            Ok,
        )
    }

    /// `_ROLES_CLAIM`, `_ROLE_OWNER`, `_ROLE_ADMIN`, `_ROLE_USER`, `_ROLE_REQUIRED` onto `claims`.
    pub(crate) fn roles(&self, claims: &mut ClaimsConfig) {
        if let Some(claim) = self.string("ROLES_CLAIM") {
            claims.roles.claim = claim;
        }
        let RoleMapping {
            owner,
            admin,
            user,
            required,
            ..
        } = &mut claims.roles;
        for (key, slot) in [
            ("ROLE_OWNER", owner),
            ("ROLE_ADMIN", admin),
            ("ROLE_USER", user),
            ("ROLE_REQUIRED", required),
        ] {
            if let Some(list) = self.list(key) {
                *slot = list;
            }
        }
    }

    pub(crate) fn missing(&self, name: &str) -> OAuthError {
        OAuthError::Config(format!("{} is required", self.key(name)))
    }

    pub(crate) fn invalid(&self, name: &str, reason: &str) -> OAuthError {
        OAuthError::Config(format!("{}: {reason}", self.key(name)))
    }
}

pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// `https` or loopback `http`, no query or fragment.
pub(crate) fn require_https(url: &Url, what: &str) -> Result<(), OAuthError> {
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(url) => {}
        scheme => {
            return Err(OAuthError::Config(format!(
                "{what} must use https (got {scheme}://{}); plain http is allowed for loopback only",
                url.host_str().unwrap_or_default()
            )));
        }
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(OAuthError::Config(format!(
            "{what} must not carry a query or fragment"
        )));
    }
    Ok(())
}

/// Append `scope` to `scopes` unless present.
pub(crate) fn ensure_scope(scopes: &mut Vec<String>, scope: &str) {
    if !scopes.iter().any(|s| s == scope) {
        scopes.push(scope.to_owned());
    }
}

/// The subject claim as a string: providers send numeric ids.
pub(crate) fn id_string(v: Option<&serde_json::Value>) -> Option<String> {
    match v? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
