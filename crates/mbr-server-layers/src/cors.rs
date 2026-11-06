//! [`Origin`] and [`CorsConfig`]: an explicit allow-list, credentials on, no wildcards.

use std::str::FromStr;
use std::time::Duration;

use http::Method;
use http::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue, ORIGIN};
use mbr_config::Lookup;
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::HardeningError;
use crate::request_id::X_REQUEST_ID;

/// Comma-separated list of allowed origins.
pub const CORS_ALLOWED_ORIGINS: &str = "CORS_ALLOWED_ORIGINS";
/// Single allowed origin, consulted when [`CORS_ALLOWED_ORIGINS`] is unset.
pub const FRONTEND_URL: &str = "FRONTEND_URL";

const DEFAULT_MAX_AGE: Duration = Duration::from_secs(600);

/// A web origin: `scheme://host[:port]`, lower-cased, no path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin(HeaderValue);

impl Origin {
    /// The origin as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.to_str().unwrap_or_default()
    }

    /// `host[:port]`, the part a `Host` header carries.
    #[must_use]
    pub fn authority(&self) -> &str {
        self.as_str()
            .split_once("://")
            .map_or("", |(_, authority)| authority)
    }

    /// The header value form.
    #[must_use]
    pub const fn header_value(&self) -> &HeaderValue {
        &self.0
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Origin {
    type Err = HardeningError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let raw = s.trim();
        let invalid = || HardeningError::InvalidOrigin {
            value: raw.to_owned(),
        };
        if raw == "*" {
            return Err(HardeningError::WildcardWithCredentials);
        }
        let (scheme, authority) = raw.split_once("://").ok_or_else(invalid)?;
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            return Err(invalid());
        }
        if authority.is_empty()
            || authority
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@' | '\\'))
        {
            return Err(invalid());
        }
        let host_end = if authority.starts_with('[') {
            authority.find(']').ok_or_else(invalid)? + 1
        } else {
            authority.find(':').unwrap_or(authority.len())
        };
        let (host, port) = authority.split_at(host_end);
        if host.is_empty() || host == "[]" {
            return Err(invalid());
        }
        if let Some(port) = port.strip_prefix(':') {
            if port.is_empty() || port.parse::<u16>().is_err() {
                return Err(invalid());
            }
        } else if !port.is_empty() {
            return Err(invalid());
        }
        let normalised = format!(
            "{}://{}",
            scheme.to_ascii_lowercase(),
            authority.to_ascii_lowercase()
        );
        HeaderValue::from_str(&normalised)
            .map(Self)
            .map_err(|_| invalid())
    }
}

/// CORS settings. Credentials are always allowed, which is why `*` is rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorsConfig {
    origins: Vec<Origin>,
    max_age: Duration,
}

impl CorsConfig {
    /// Allow exactly `origins`.
    pub fn new(origins: impl IntoIterator<Item = Origin>) -> Self {
        Self {
            origins: origins.into_iter().collect(),
            max_age: DEFAULT_MAX_AGE,
        }
    }

    /// `CORS_ALLOWED_ORIGINS` (comma list) or else `FRONTEND_URL`; `None` when neither is set.
    ///
    /// # Errors
    /// [`HardeningError::InvalidOrigin`] for a malformed entry,
    /// [`HardeningError::WildcardWithCredentials`] for `*`.
    pub fn from_lookup(lookup: &impl Lookup) -> Result<Option<Self>, HardeningError> {
        let raw = lookup
            .get(CORS_ALLOWED_ORIGINS)
            .filter(|v| !v.trim().is_empty())
            .or_else(|| lookup.get(FRONTEND_URL).filter(|v| !v.trim().is_empty()));
        let Some(raw) = raw else {
            return Ok(None);
        };
        let origins = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Origin::from_str)
            .collect::<Result<Vec<_>, _>>()?;
        if origins.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self::new(origins)))
    }

    /// How long browsers may cache a preflight (default 600 s).
    #[must_use]
    pub const fn max_age(mut self, max_age: Duration) -> Self {
        self.max_age = max_age;
        self
    }

    /// The allowed origins.
    #[must_use]
    pub fn origins(&self) -> &[Origin] {
        &self.origins
    }

    /// The `tower-http` layer with the contract's exact header set.
    pub fn layer(&self) -> CorsLayer {
        let list: Vec<HeaderValue> = self.origins.iter().map(|o| o.0.clone()).collect();
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(list))
            .allow_credentials(true)
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
            ])
            .allow_headers([CONTENT_TYPE, AUTHORIZATION, X_REQUEST_ID.clone()])
            .expose_headers([X_REQUEST_ID.clone()])
            .max_age(self.max_age)
            .vary([ORIGIN])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalises() {
        let origin: Origin = "HTTPS://App.Example.com:8443"
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(origin.as_str(), "https://app.example.com:8443");
        assert_eq!(origin.authority(), "app.example.com:8443");
        let v6: Origin = "http://[::1]:3000"
            .parse()
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(v6.authority(), "[::1]:3000");
    }

    #[test]
    fn rejects_bad_shapes() {
        for bad in [
            "example.com",
            "ftp://example.com",
            "https://example.com/",
            "https://example.com/app",
            "https://",
            "https://example.com:abc",
            "https://user@example.com",
            "https://exa mple.com",
        ] {
            assert!(
                matches!(
                    bad.parse::<Origin>(),
                    Err(HardeningError::InvalidOrigin { .. })
                ),
                "{bad}"
            );
        }
        assert!(matches!(
            "*".parse::<Origin>(),
            Err(HardeningError::WildcardWithCredentials)
        ));
    }
}
