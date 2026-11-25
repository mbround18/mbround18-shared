//! A builder for the claim sets `FakeProvider` signs.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mbr_auth_core::Claims;
use serde_json::{Map, Value, json};

/// Build a [`Claims`] map fluently.
///
/// ```
/// use mbr_auth_testkit::ClaimsBuilder;
/// let claims = ClaimsBuilder::new("alice")
///     .email("alice@example.test")
///     .roles("realm_access.roles", ["admin"])
///     .build();
/// assert_eq!(claims["realm_access"]["roles"][0], "admin");
/// ```
#[derive(Clone, Debug, Default)]
pub struct ClaimsBuilder(Claims);

impl ClaimsBuilder {
    /// Start with `sub`.
    #[must_use]
    pub fn new(subject: &str) -> Self {
        Self::default().sub(subject)
    }

    /// Set `sub`.
    #[must_use]
    #[allow(clippy::should_implement_trait, reason = "`sub` is the JWT claim name")]
    pub fn sub(self, subject: &str) -> Self {
        self.extra("sub", subject)
    }

    /// Set `email` (and `email_verified = true`).
    #[must_use]
    pub fn email(self, email: &str) -> Self {
        self.extra("email", email).extra("email_verified", true)
    }

    /// Set `name`.
    #[must_use]
    pub fn name(self, name: &str) -> Self {
        self.extra("name", name)
    }

    /// Set `iss`.
    #[must_use]
    pub fn iss(self, issuer: &str) -> Self {
        self.extra("iss", issuer)
    }

    /// Set `aud` to one value.
    #[must_use]
    pub fn aud(self, audience: &str) -> Self {
        self.extra("aud", audience)
    }

    /// Set `aud` to several values.
    #[must_use]
    pub fn auds<I, S>(self, audiences: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let v: Vec<String> = audiences.into_iter().map(Into::into).collect();
        self.extra("aud", v)
    }

    /// Set `azp`.
    #[must_use]
    pub fn azp(self, party: &str) -> Self {
        self.extra("azp", party)
    }

    /// Set `nonce`.
    #[must_use]
    pub fn nonce(self, nonce: &str) -> Self {
        self.extra("nonce", nonce)
    }

    /// Set `scope` (space-separated).
    #[must_use]
    pub fn scope(self, scope: &str) -> Self {
        self.extra("scope", scope)
    }

    /// Set `exp` as seconds since the epoch.
    #[must_use]
    pub fn exp(self, at: SystemTime) -> Self {
        self.extra("exp", unix(at))
    }

    /// Set `exp` relative to `now`.
    #[must_use]
    pub fn exp_in(self, now: SystemTime, ttl: Duration) -> Self {
        self.exp(now + ttl)
    }

    /// Set `nbf`.
    #[must_use]
    pub fn nbf(self, at: SystemTime) -> Self {
        self.extra("nbf", unix(at))
    }

    /// Set `iat`.
    #[must_use]
    pub fn iat(self, at: SystemTime) -> Self {
        self.extra("iat", unix(at))
    }

    /// Put `values` at a dotted `path` (`roles`, `realm_access.roles`,
    /// `resource_access.keel.roles`), creating intermediate objects.
    #[must_use]
    pub fn roles<I, S>(mut self, path: &str, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let list: Vec<Value> = values
            .into_iter()
            .map(|s| Value::String(s.into()))
            .collect();
        let mut segs: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        let Some(leaf) = segs.pop() else { return self };
        let mut cur: &mut Map<String, Value> = &mut self.0;
        for seg in segs {
            let slot = cur
                .entry(seg.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !slot.is_object() {
                *slot = Value::Object(Map::new());
            }
            cur = slot
                .as_object_mut()
                .unwrap_or_else(|| unreachable!("just made an object"));
        }
        cur.insert(leaf.to_owned(), Value::Array(list));
        self
    }

    /// Set the `groups` claim.
    #[must_use]
    pub fn groups<I, S>(self, groups: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles("groups", groups)
    }

    /// Keycloak fixture: realm roles, `resource_access.<client>.roles` for each client, and
    /// `groups`.
    #[must_use]
    pub fn keycloak<'a>(
        self,
        realm_roles: &[&str],
        clients: &[(&'a str, &[&'a str])],
        groups: &[&str],
    ) -> Self {
        let mut b = self
            .roles("realm_access.roles", realm_roles.iter().copied())
            .groups(groups.iter().copied());
        for (client, roles) in clients {
            b = b.roles(
                &format!("resource_access.{client}.roles"),
                roles.iter().copied(),
            );
        }
        b
    }

    /// Set any claim.
    #[must_use]
    pub fn extra(mut self, key: &str, value: impl serde::Serialize) -> Self {
        self.0.insert(key.to_owned(), json!(value));
        self
    }

    /// Remove a claim (for forgeries such as a missing `sub`).
    #[must_use]
    pub fn without(mut self, key: &str) -> Self {
        self.0.remove(key);
        self
    }

    /// Finish.
    #[must_use]
    pub fn build(self) -> Claims {
        self.0
    }
}

impl From<Claims> for ClaimsBuilder {
    fn from(c: Claims) -> Self {
        Self(c)
    }
}

/// Seconds since the Unix epoch, saturating at zero.
#[must_use]
pub fn unix(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
