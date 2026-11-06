//! `__Host-` session and CSRF cookies. See `contracts/csrf.md`.

use std::fmt::Write as _;
use std::time::Duration;

use http::{HeaderMap, HeaderValue, header::COOKIE};
use mbr_auth_core::AuthError;
use secrecy::{ExposeSecret as _, SecretString};
use url::Url;

/// `SameSite` for the session cookie. The CSRF cookie is always `Strict`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SameSite {
    /// Top-level navigations from other sites (an `IdP` redirect) carry the cookie.
    #[default]
    Lax,
    /// Never sent cross-site; deployments with a landing page can opt in.
    Strict,
}

impl SameSite {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Lax => "Lax",
            Self::Strict => "Strict",
        }
    }
}

/// Names and attributes of the two cookies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieConfig {
    /// Base name; `"session"` → `__Host-session`.
    pub name: String,
    /// The service's public origin.
    pub public_origin: Url,
    /// Session-cookie `SameSite` (default `Lax`).
    pub same_site: SameSite,
    /// Whether `Secure` is set (always, except on loopback `http://`).
    pub secure: bool,
    /// Whether the `__Host-` prefix is used (always, except on loopback `http://`).
    pub host_prefix: bool,
}

/// Whether `url` points at `localhost`, `127.0.0.0/8` or `::1`.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

impl CookieConfig {
    /// Cookies named after `name` for a service at `origin`.
    ///
    /// `https://` origins and loopback `http://` origins are accepted; the latter drop `__Host-`
    /// and `Secure` because browsers refuse them on plain HTTP.
    ///
    /// # Errors
    /// [`AuthError::Config`] for any other `http://` origin, or one without a host.
    pub fn from_public_origin(name: &str, origin: &Url) -> Result<Self, AuthError> {
        if origin.host().is_none() {
            return Err(AuthError::Config(format!(
                "PUBLIC_ORIGIN {origin} has no host"
            )));
        }
        let hardened = match origin.scheme() {
            "https" => true,
            "http" if is_loopback(origin) => false,
            "http" => {
                return Err(AuthError::Config(format!(
                    "PUBLIC_ORIGIN {origin} is plain http on a non-loopback host; session cookies \
                     require https"
                )));
            }
            other => {
                return Err(AuthError::Config(format!(
                    "PUBLIC_ORIGIN {origin} has unsupported scheme {other}"
                )));
            }
        };
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == ';' || c == '=') {
            return Err(AuthError::Config(format!(
                "cookie name {name:?} is empty or contains a separator"
            )));
        }
        Ok(Self {
            name: name.to_owned(),
            public_origin: origin.clone(),
            same_site: SameSite::Lax,
            secure: hardened,
            host_prefix: hardened,
        })
    }

    /// Set the session cookie's `SameSite`.
    #[must_use]
    pub const fn same_site(mut self, same_site: SameSite) -> Self {
        self.same_site = same_site;
        self
    }

    /// `__Host-<name>` (or `<name>` on loopback http).
    #[must_use]
    pub fn session_cookie_name(&self) -> String {
        if self.host_prefix {
            format!("__Host-{}", self.name)
        } else {
            self.name.clone()
        }
    }

    /// `<session cookie name>-csrf`.
    #[must_use]
    pub fn csrf_cookie_name(&self) -> String {
        format!("{}-csrf", self.session_cookie_name())
    }

    fn attributes(
        &self,
        name: &str,
        value: &str,
        http_only: bool,
        same_site: SameSite,
        max_age: u64,
    ) -> HeaderValue {
        let mut s = format!("{name}={value}; Path=/");
        if http_only {
            s.push_str("; HttpOnly");
        }
        if self.secure {
            s.push_str("; Secure");
        }
        let _ = write!(s, "; SameSite={}; Max-Age={max_age}", same_site.as_str());
        let mut v = HeaderValue::from_str(&s).unwrap_or_else(|_| {
            // Names are validated at construction and values are hex/base64url; a failure here
            // would be a token generator bug, and an empty deletion cookie is the safe fallback.
            HeaderValue::from_static("")
        });
        v.set_sensitive(true);
        v
    }

    /// `Set-Cookie` for the session token: `HttpOnly; Secure; SameSite=<cfg>; Path=/`.
    #[must_use]
    pub fn set_session(&self, token: &SecretString, max_age: Duration) -> HeaderValue {
        self.attributes(
            &self.session_cookie_name(),
            token.expose_secret(),
            true,
            self.same_site,
            max_age.as_secs(),
        )
    }

    /// `Set-Cookie` for the CSRF token: `Secure; SameSite=Strict; Path=/`, readable by scripts.
    #[must_use]
    pub fn set_csrf(&self, csrf: &str, max_age: Duration) -> HeaderValue {
        self.attributes(
            &self.csrf_cookie_name(),
            csrf,
            false,
            SameSite::Strict,
            max_age.as_secs(),
        )
    }

    /// Delete the session cookie (`Max-Age=0`, same attributes).
    #[must_use]
    pub fn clear_session(&self) -> HeaderValue {
        self.attributes(&self.session_cookie_name(), "", true, self.same_site, 0)
    }

    /// Delete the CSRF cookie.
    #[must_use]
    pub fn clear_csrf(&self) -> HeaderValue {
        self.attributes(&self.csrf_cookie_name(), "", false, SameSite::Strict, 0)
    }
}

/// The value of cookie `name`, scanning every `Cookie` header; first match wins. Values are
/// returned as sent (no percent-decoding).
#[must_use]
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}
