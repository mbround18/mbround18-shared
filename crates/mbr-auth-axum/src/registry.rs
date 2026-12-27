//! The browser login providers an [`crate::AuthState`] serves, keyed by registry id.
//!
//! The id is what appears in `<prefix>/<id>/login`, in the session's `provider` field and in
//! `GET <prefix>/providers`. [`crate::AuthStateBuilder::provider`] registers a provider under
//! its own `name()`; [`crate::AuthStateBuilder::provider_as`] picks the id, so two OIDC issuers
//! can sit side by side.

use std::sync::Arc;

use mbr_auth_core::{AuthError, SharedProvider};

/// Registered providers, in registration order.
#[derive(Clone, Default)]
pub struct ProviderRegistry {
    entries: Arc<[(String, SharedProvider)]>,
}

impl ProviderRegistry {
    /// Build from `(id, provider)` pairs.
    ///
    /// # Errors
    /// [`AuthError::Config`] when an id is not `^[a-z][a-z0-9-]{0,31}$`, is reserved, or
    /// appears twice.
    pub fn new(entries: Vec<(String, SharedProvider)>) -> Result<Self, AuthError> {
        for (i, (id, _)) in entries.iter().enumerate() {
            validate_id(id)?;
            if entries[..i].iter().any(|(seen, _)| seen == id) {
                return Err(AuthError::Config(format!(
                    "provider id {id:?} is registered twice"
                )));
            }
        }
        Ok(Self {
            entries: entries.into(),
        })
    }

    /// The provider registered as `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&SharedProvider> {
        self.entries.iter().find(|(k, _)| k == id).map(|(_, p)| p)
    }

    /// The only provider, when exactly one is registered: what the legacy
    /// `<prefix>/login` and `<prefix>/callback` routes serve.
    #[must_use]
    pub fn single(&self) -> Option<(&str, &SharedProvider)> {
        match &*self.entries {
            [(id, p)] => Some((id.as_str(), p)),
            _ => None,
        }
    }

    /// `(id, provider)` in registration order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &SharedProvider)> {
        self.entries.iter().map(|(id, p)| (id.as_str(), p))
    }

    /// Registered ids, in registration order.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(id, _)| id.as_str())
    }

    /// How many providers are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No provider is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl std::fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.ids()).finish()
    }
}

/// Ids that would collide with fixed routes under the prefix.
const RESERVED: &[&str] = &[
    "login",
    "callback",
    "logout",
    "me",
    "providers",
    "passkeys",
    "recovery",
    "invitations",
    "approval",
];

fn validate_id(id: &str) -> Result<(), AuthError> {
    let mut chars = id.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        return Err(AuthError::Config(format!(
            "provider id {id:?} must match ^[a-z][a-z0-9-]{{0,31}}$"
        )));
    }
    if RESERVED.contains(&id) {
        return Err(AuthError::Config(format!(
            "provider id {id:?} is reserved for a built-in route"
        )));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use mbr_auth_testkit::FakeProvider;
    use mbr_testkit::FakeClock;
    use url::Url;

    use super::*;

    fn p() -> SharedProvider {
        let issuer = Url::parse("https://issuer.test").unwrap();
        Arc::new(FakeProvider::new(issuer, Arc::new(FakeClock::epoch())))
    }

    #[test]
    fn ids_are_validated_and_unique() {
        let r =
            ProviderRegistry::new(vec![("keycloak".into(), p()), ("github".into(), p())]).unwrap();
        assert_eq!(r.ids().collect::<Vec<_>>(), ["keycloak", "github"]);
        assert!(r.get("github").is_some());
        assert!(r.get("nope").is_none());
        assert!(r.single().is_none());

        for bad in ["", "Keycloak", "1kc", "kc_1", "login", &"a".repeat(33)] {
            assert!(
                ProviderRegistry::new(vec![(bad.to_owned(), p())]).is_err(),
                "{bad:?} accepted"
            );
        }
        assert!(ProviderRegistry::new(vec![("kc".into(), p()), ("kc".into(), p())]).is_err());
    }

    #[test]
    fn single_only_with_exactly_one() {
        assert!(ProviderRegistry::default().single().is_none());
        let r = ProviderRegistry::new(vec![("kc".into(), p())]).unwrap();
        assert_eq!(r.single().map(|(id, _)| id), Some("kc"));
    }
}
