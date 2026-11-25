//! What a declaration names: provider ids, display names and kinds.

use mbr_auth_core::SharedProvider;

/// Which claims preset an `oidc` provider starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OidcPreset {
    /// Keycloak realm roles, client roles and groups.
    Keycloak,
    /// Plain `roles` / `groups` claims.
    Generic,
    /// Google: fixed issuer, `hd` allow-list.
    Google,
}

/// The kind of a declared provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// An OIDC issuer (Keycloak, Google, any other).
    Oidc {
        /// The claims preset.
        preset: OidcPreset,
    },
    /// GitHub OAuth.
    GitHub,
    /// Discord OAuth.
    Discord,
    /// Passkeys (`WebAuthn`): no redirect provider.
    Passkeys,
}

impl ProviderKind {
    /// The wire label: `oidc`, `github`, `discord` or `passkeys`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Oidc { .. } => "oidc",
            Self::GitHub => "github",
            Self::Discord => "discord",
            Self::Passkeys => "passkeys",
        }
    }
}

/// One declared provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProviderSpec {
    /// Registry id: `^[a-z][a-z0-9-]{0,31}$`, unique per declaration.
    pub id: &'static str,
    /// What a sign-in page shows.
    pub display_name: &'static str,
    /// The kind.
    pub kind: ProviderKind,
}

impl ProviderSpec {
    /// The environment variable prefix: the id uppercased, `-` replaced by `_`.
    #[must_use]
    pub fn env_prefix(&self) -> String {
        self.id.to_ascii_uppercase().replace('-', "_")
    }
}

/// Implemented by `#[auth_providers]`; may be written by hand.
pub trait Declaration {
    /// The declared providers, in declaration order.
    const SPECS: &'static [ProviderSpec];
}

/// One enabled provider. `provider` is `None` only for passkeys.
#[derive(Clone)]
pub struct LoadedProvider {
    /// What was declared.
    pub spec: ProviderSpec,
    /// The configured adapter.
    pub provider: Option<SharedProvider>,
}

impl std::fmt::Debug for LoadedProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedProvider")
            .field("spec", &self.spec)
            .field("provider", &self.provider.as_ref().map(|p| p.name()))
            .finish()
    }
}

/// The enabled providers of a declaration, in declaration order.
#[derive(Clone, Debug, Default)]
pub struct LoadedProviders {
    /// Enabled providers (passkeys included, with no adapter).
    pub providers: Vec<LoadedProvider>,
    /// Passkeys are declared and enabled.
    pub passkeys: bool,
}

impl LoadedProviders {
    /// `(id, adapter)` for every redirect provider, in order.
    pub fn redirect_providers(&self) -> impl Iterator<Item = (&'static str, &SharedProvider)> {
        self.providers
            .iter()
            .filter_map(|p| p.provider.as_ref().map(|a| (p.spec.id, a)))
    }
}

/// Check ids and uniqueness. The macro checks the same at compile time; this catches
/// hand-written [`Declaration`]s.
///
/// # Errors
/// A message naming the offending id.
pub fn validate(specs: &[ProviderSpec]) -> Result<(), String> {
    if specs.is_empty() {
        return Err("declare at least one provider".to_owned());
    }
    for (i, s) in specs.iter().enumerate() {
        if !valid_id(s.id) {
            return Err(format!(
                "provider id {:?} must match [a-z][a-z0-9-]{{0,31}}",
                s.id
            ));
        }
        if specs[..i].iter().any(|p| p.id == s.id) {
            return Err(format!("duplicate provider id {:?}", s.id));
        }
        if s.kind == ProviderKind::Passkeys && specs[..i].iter().any(|p| p.kind == s.kind) {
            return Err("passkeys declared twice".to_owned());
        }
    }
    Ok(())
}

/// `^[a-z][a-z0-9-]{0,31}$`.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const KC: ProviderSpec = ProviderSpec {
        id: "keycloak",
        display_name: "Keycloak",
        kind: ProviderKind::Oidc {
            preset: OidcPreset::Keycloak,
        },
    };
    const GH: ProviderSpec = ProviderSpec {
        id: "github",
        display_name: "GitHub",
        kind: ProviderKind::GitHub,
    };

    struct Hand;
    impl Declaration for Hand {
        const SPECS: &'static [ProviderSpec] = &[KC, GH];
    }

    #[test]
    fn hand_written_declarations_validate() {
        assert_eq!(validate(Hand::SPECS), Ok(()));
        assert_eq!(KC.kind.label(), "oidc");
        let corp = ProviderSpec {
            id: "corp-sso",
            ..KC
        };
        assert_eq!(corp.env_prefix(), "CORP_SSO");
    }

    #[test]
    fn bad_ids_duplicates_and_empty_are_rejected() {
        assert!(validate(&[]).is_err());
        assert!(validate(&[KC, KC]).unwrap_err().contains("duplicate"));
        for bad in ["", "Key", "1kc", "kc_1", "key cloak"] {
            let s = ProviderSpec { id: bad, ..KC };
            assert!(validate(&[s]).is_err(), "{bad:?} accepted");
        }
        let long: &'static str = Box::leak("a".repeat(33).into_boxed_str());
        assert!(!valid_id(long));
        assert!(valid_id(&long[..32]));
    }
}
