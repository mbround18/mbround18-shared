//! Redirect addresses (research R6): `https` anywhere, `http` only to this machine; exact
//! matching, except a loopback address's port.

use url::Url;

use crate::error::{AuthzError, Result};

/// Whether `uri` is `http` to `localhost`, `127.0.0.1` or `[::1]`.
#[must_use]
pub fn is_loopback(uri: &Url) -> bool {
    uri.scheme() == "http" && matches!(uri.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Whether `uri` may be registered: `https` with a host, or loopback `http`; no fragment, no
/// user info.
///
/// # Errors
/// [`AuthzError::InvalidRedirectUri`] saying why.
pub fn check_registrable(uri: &Url) -> Result<()> {
    if uri.fragment().is_some() {
        return Err(AuthzError::InvalidRedirectUri(
            "a redirect address may not have a fragment",
        ));
    }
    if !uri.username().is_empty() || uri.password().is_some() {
        return Err(AuthzError::InvalidRedirectUri(
            "a redirect address may not hold user info",
        ));
    }
    match uri.scheme() {
        "https" if uri.host_str().is_some() => Ok(()),
        "http" if is_loopback(uri) => Ok(()),
        "http" => Err(AuthzError::InvalidRedirectUri(
            "http is allowed only to localhost",
        )),
        _ => Err(AuthzError::InvalidRedirectUri(
            "a redirect address must be https or loopback http",
        )),
    }
}

/// Whether `presented` matches `registered`: exactly, except that the port of a loopback
/// address may differ (RFC 8252 §7.3).
#[must_use]
pub fn matches(registered: &Url, presented: &Url) -> bool {
    if is_loopback(registered) && is_loopback(presented) {
        let mut a = registered.clone();
        let mut b = presented.clone();
        // Clearing the port can't fail on http URLs.
        let _ = a.set_port(None);
        let _ = b.set_port(None);
        a.as_str() == b.as_str()
    } else {
        registered.as_str() == presented.as_str()
    }
}

/// The registered address `presented` matches, if any.
#[must_use]
pub fn find<'a>(registered: &'a [Url], presented: &Url) -> Option<&'a Url> {
    registered.iter().find(|r| matches(r, presented))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn registrable() {
        assert!(check_registrable(&u("https://app.test/cb")).is_ok());
        assert!(check_registrable(&u("http://localhost:1234/cb")).is_ok());
        assert!(check_registrable(&u("http://127.0.0.1/cb")).is_ok());
        assert!(check_registrable(&u("http://[::1]:9/cb")).is_ok());
        assert!(check_registrable(&u("http://example.com/cb")).is_err());
        assert!(check_registrable(&u("https://app.test/cb#x")).is_err());
        assert!(check_registrable(&u("https://user@app.test/cb")).is_err());
        assert!(check_registrable(&u("cursor://callback")).is_err());
    }

    #[test]
    fn matching() {
        assert!(matches(
            &u("http://localhost/cb"),
            &u("http://localhost:1234/cb")
        ));
        assert!(matches(
            &u("http://localhost:9/cb"),
            &u("http://localhost:1234/cb")
        ));
        assert!(!matches(
            &u("http://localhost/cb"),
            &u("http://127.0.0.1/cb")
        ));
        assert!(!matches(
            &u("http://localhost/cb"),
            &u("http://localhost/other")
        ));
        assert!(matches(&u("https://a.test/cb"), &u("https://a.test/cb")));
        assert!(!matches(
            &u("https://a.test/cb?x=1"),
            &u("https://a.test/cb")
        ));
        assert!(!matches(&u("https://a.test/cb/"), &u("https://a.test/cb")));
        assert!(!matches(
            &u("https://a.test:8443/cb"),
            &u("https://a.test/cb")
        ));
    }
}
