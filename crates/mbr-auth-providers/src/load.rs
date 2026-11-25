//! Load a [`Declaration`] from the environment: see
//! `specs/016-auth-provider-macros/contracts/provider-env.md`.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use mbr_auth_core::SharedProvider;
use mbr_config::{Lookup, Resolver};
use mbr_testkit::{Clock, SystemClock};
use url::Url;

use crate::spec::{
    Declaration, LoadedProvider, LoadedProviders, OidcPreset, ProviderKind, ProviderSpec, validate,
};

/// Google's fixed issuer.
pub const GOOGLE_ISSUER: &str = "https://accounts.google.com";

/// The route prefix the default redirect URLs assume (`mbr-auth-axum`'s default).
const AUTH_PREFIX: &str = "/auth";

/// One configuration problem. Names a variable, never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigProblem {
    /// The variable, e.g. `KEYCLOAK_CLIENT_ID`.
    pub var: String,
    /// What is wrong with it.
    pub reason: String,
}

/// Why a declaration could not be loaded. Display never contains a value.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum ProviderLoadError {
    /// One or more variables are missing or invalid.
    #[error("{}", ConfigList(.0))]
    Config(Vec<ConfigProblem>),
    /// Every declared provider is disabled.
    #[error("no auth provider is enabled; set at least one <ID>_ENABLED=true")]
    NoneEnabled,
    /// OIDC discovery failed for `id`.
    #[error("auth provider {id:?}: discovery failed: {source}")]
    Discovery {
        /// The provider id.
        id: &'static str,
        /// The adapter's error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// A hand-written declaration is invalid.
    #[error("invalid provider declaration: {0}")]
    InvalidSpec(String),
}

struct ConfigList<'a>(&'a [ConfigProblem]);

impl fmt::Display for ConfigList<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.0.len();
        let s = if n == 1 { "" } else { "s" };
        write!(
            f,
            "auth provider configuration is invalid ({n} problem{s}):"
        )?;
        for p in self.0 {
            write!(f, "\n  {}: {}", p.var, p.reason)?;
        }
        Ok(())
    }
}

/// [`load_with_clock`] with the system clock.
///
/// # Errors
/// See [`load_with_clock`].
pub async fn load<D: Declaration>(
    lookup: &impl Lookup,
    public_origin: &Url,
) -> Result<LoadedProviders, ProviderLoadError> {
    load_with_clock::<D>(lookup, public_origin, Arc::new(SystemClock)).await
}

/// Validate every enabled provider of `D`, then build them (OIDC discovery included).
///
/// # Errors
/// [`ProviderLoadError::Config`] lists every problem found across all providers before any
/// network call; [`ProviderLoadError::NoneEnabled`], [`ProviderLoadError::Discovery`] and
/// [`ProviderLoadError::InvalidSpec`] as named.
pub async fn load_with_clock<D: Declaration>(
    lookup: &impl Lookup,
    public_origin: &Url,
    clock: Arc<dyn Clock>,
) -> Result<LoadedProviders, ProviderLoadError> {
    validate(D::SPECS).map_err(ProviderLoadError::InvalidSpec)?;

    let mut problems = Vec::new();
    let enabled: Vec<&ProviderSpec> = D::SPECS
        .iter()
        .filter(|s| is_enabled(lookup, s, &mut problems))
        .collect();
    if !problems.is_empty() {
        return Err(ProviderLoadError::Config(problems));
    }
    if enabled.is_empty() {
        return Err(ProviderLoadError::NoneEnabled);
    }
    let redirects = enabled
        .iter()
        .filter(|s| s.kind != ProviderKind::Passkeys)
        .count();

    let mut overlays = Vec::with_capacity(enabled.len());
    for spec in &enabled {
        let overlay = Overlay::new(lookup, spec, public_origin, redirects > 1);
        precheck(&overlay, spec, &mut problems);
        overlays.push(overlay);
    }
    if !problems.is_empty() {
        return Err(ProviderLoadError::Config(problems));
    }

    let mut out = LoadedProviders::default();
    for (spec, overlay) in enabled.into_iter().zip(&overlays) {
        let provider = build(spec, overlay, public_origin, &clock, &mut problems).await?;
        if spec.kind == ProviderKind::Passkeys {
            out.passkeys = true;
        }
        out.providers.push(LoadedProvider {
            spec: *spec,
            provider,
        });
    }
    if !problems.is_empty() {
        return Err(ProviderLoadError::Config(problems));
    }
    for p in &out.providers {
        tracing::info!(target: "mbr_auth", provider = p.spec.id, kind = p.spec.kind.label(), "auth provider enabled");
    }
    Ok(out)
}

fn var(spec: &ProviderSpec, key: &str) -> String {
    format!("{}_{key}", spec.env_prefix())
}

fn problem(var: String, reason: &str) -> ConfigProblem {
    ConfigProblem {
        var,
        reason: reason.to_owned(),
    }
}

fn is_enabled(
    lookup: &impl Lookup,
    spec: &ProviderSpec,
    problems: &mut Vec<ConfigProblem>,
) -> bool {
    let key = var(spec, "ENABLED");
    match lookup.get(&key).as_deref().map(str::trim) {
        None | Some("") => true,
        Some(v) if v.eq_ignore_ascii_case("true") || v == "1" || v.eq_ignore_ascii_case("yes") => {
            true
        }
        Some(v) if v.eq_ignore_ascii_case("false") || v == "0" || v.eq_ignore_ascii_case("no") => {
            false
        }
        Some(_) => {
            problems.push(problem(key, "expected true or false"));
            false
        }
    }
}

/// The caller's lookup plus the loader's rules: forced values (Google's issuer), then the
/// caller's own values, then defaults (redirect URL, claims preset, the `_ISSUER_URL` alias).
struct Overlay<'a, L> {
    base: &'a L,
    forced: HashMap<String, String>,
    defaults: HashMap<String, String>,
}

impl<'a, L: Lookup> Overlay<'a, L> {
    fn new(base: &'a L, spec: &ProviderSpec, origin: &Url, several: bool) -> Self {
        let mut forced = HashMap::new();
        let mut defaults = HashMap::new();
        let path = if several {
            format!("{AUTH_PREFIX}/{}/callback", spec.id)
        } else {
            format!("{AUTH_PREFIX}/callback")
        };
        if let Ok(u) = origin.join(&path) {
            defaults.insert(var(spec, "REDIRECT_URL"), u.to_string());
        }
        if let ProviderKind::Oidc { preset } = spec.kind {
            if let Some(alias) = base.get(&var(spec, "ISSUER_URL")) {
                defaults.insert(var(spec, "ISSUER"), alias);
            }
            match preset {
                OidcPreset::Keycloak => {
                    defaults.insert(var(spec, "CLAIMS_PRESET"), "keycloak".to_owned());
                }
                OidcPreset::Generic => {
                    defaults.insert(var(spec, "CLAIMS_PRESET"), "generic".to_owned());
                }
                OidcPreset::Google => {
                    defaults.insert(var(spec, "CLAIMS_PRESET"), "google".to_owned());
                    forced.insert(var(spec, "ISSUER"), GOOGLE_ISSUER.to_owned());
                }
            }
        }
        Self {
            base,
            forced,
            defaults,
        }
    }
}

impl<L: Lookup> Lookup for Overlay<'_, L> {
    fn get(&self, key: &str) -> Option<String> {
        self.forced
            .get(key)
            .cloned()
            .or_else(|| self.base.get(key))
            .or_else(|| self.defaults.get(key).cloned())
    }

    fn vars(&self) -> Vec<(String, String)> {
        let mut all: HashMap<String, String> = self.defaults.clone();
        all.extend(self.base.vars());
        all.extend(self.forced.clone());
        all.into_iter().collect()
    }
}

/// Required-variable checks, so every missing variable is reported at once.
fn precheck(env: &impl Lookup, spec: &ProviderSpec, problems: &mut Vec<ConfigProblem>) {
    let present = |key: &str| {
        env.get(&var(spec, key))
            .is_some_and(|v| !v.trim().is_empty())
    };
    let secret = |problems: &mut Vec<ConfigProblem>| {
        let key = var(spec, "CLIENT_SECRET");
        match Resolver::from_lookup(env).secret_opt(&key) {
            Ok(Some(_)) => {}
            Ok(None) => problems.push(problem(key.clone(), &format!("missing (or {key}_FILE)"))),
            Err(_) => problems.push(problem(key, "could not be read")),
        }
    };
    match spec.kind {
        ProviderKind::Passkeys => {}
        ProviderKind::Oidc { preset } => {
            if !present("ISSUER") {
                problems.push(problem(var(spec, "ISSUER"), "missing"));
            }
            if !present("CLIENT_ID") {
                problems.push(problem(var(spec, "CLIENT_ID"), "missing"));
            }
            if preset == OidcPreset::Google {
                secret(problems);
            }
        }
        ProviderKind::GitHub | ProviderKind::Discord => {
            if !present("CLIENT_ID") {
                problems.push(problem(var(spec, "CLIENT_ID"), "missing"));
            }
            secret(problems);
        }
    }
}

/// Build one adapter. Adapter config errors become problems; discovery errors return.
#[allow(clippy::unused_async)] // async only with the oidc feature
async fn build(
    spec: &ProviderSpec,
    env: &impl Lookup,
    origin: &Url,
    clock: &Arc<dyn Clock>,
    problems: &mut Vec<ConfigProblem>,
) -> Result<Option<SharedProvider>, ProviderLoadError> {
    let prefix = spec.env_prefix();
    let adapter_problem = |problems: &mut Vec<ConfigProblem>, e: &dyn fmt::Display| {
        problems.push(ConfigProblem {
            var: format!("{prefix}_*"),
            reason: e.to_string(),
        });
    };
    let _ = (env, origin, clock, &adapter_problem);
    match spec.kind {
        ProviderKind::Passkeys => Ok(None),
        #[cfg(feature = "oidc")]
        ProviderKind::Oidc { .. } => {
            use mbr_auth_oidc::{OidcConfig, OidcError, OidcProvider};
            let cfg = match OidcConfig::from_env_prefixed(env, &prefix, origin) {
                Ok(c) => c,
                Err(e) => {
                    adapter_problem(problems, &e);
                    return Ok(None);
                }
            };
            match OidcProvider::discover(cfg, Arc::clone(clock)).await {
                Ok(p) => Ok(Some(Arc::new(p))),
                Err(OidcError::Config(reason)) => {
                    adapter_problem(problems, &reason);
                    Ok(None)
                }
                Err(e) => Err(ProviderLoadError::Discovery {
                    id: spec.id,
                    source: Box::new(e),
                }),
            }
        }
        #[cfg(feature = "github")]
        ProviderKind::GitHub => {
            use mbr_auth_oauth::{GitHub, GitHubConfig};
            match GitHubConfig::from_env_prefixed(env, &prefix, origin)
                .and_then(|c| GitHub::with_clock(c, Arc::clone(clock)))
            {
                Ok(p) => Ok(Some(Arc::new(p))),
                Err(e) => {
                    adapter_problem(problems, &e);
                    Ok(None)
                }
            }
        }
        #[cfg(feature = "discord")]
        ProviderKind::Discord => {
            use mbr_auth_oauth::{Discord, DiscordConfig};
            match DiscordConfig::from_env_prefixed(env, &prefix, origin)
                .and_then(|c| Discord::with_clock(c, Arc::clone(clock)))
            {
                Ok(p) => Ok(Some(Arc::new(p))),
                Err(e) => {
                    adapter_problem(problems, &e);
                    Ok(None)
                }
            }
        }
        #[allow(unreachable_patterns)]
        kind => {
            problems.push(problem(
                var(spec, "ENABLED"),
                &format!(
                    "provider kind `{}` needs the `{}` feature of mbr-auth-providers",
                    kind.label(),
                    if matches!(kind, ProviderKind::Oidc { .. }) {
                        "oidc"
                    } else {
                        kind.label()
                    }
                ),
            ));
            Ok(None)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const ORIGIN: &str = "https://app.example";

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn origin() -> Url {
        Url::parse(ORIGIN).unwrap()
    }

    struct KcGh;
    impl Declaration for KcGh {
        const SPECS: &'static [ProviderSpec] = &[
            ProviderSpec {
                id: "keycloak",
                display_name: "Keycloak",
                kind: ProviderKind::Oidc {
                    preset: OidcPreset::Keycloak,
                },
            },
            ProviderSpec {
                id: "git-hub",
                display_name: "GitHub",
                kind: ProviderKind::GitHub,
            },
            ProviderSpec {
                id: "passkeys",
                display_name: "Passkey",
                kind: ProviderKind::Passkeys,
            },
        ];
    }

    #[tokio::test]
    async fn every_missing_variable_is_reported_without_values() {
        let lookup = env(&[("GIT_HUB_CLIENT_ID", "very-secret-id")]);
        let err = load::<KcGh>(&lookup, &origin()).await.unwrap_err();
        let ProviderLoadError::Config(problems) = &err else {
            panic!("{err}");
        };
        let vars: Vec<_> = problems.iter().map(|p| p.var.as_str()).collect();
        assert_eq!(
            vars,
            [
                "KEYCLOAK_ISSUER",
                "KEYCLOAK_CLIENT_ID",
                "GIT_HUB_CLIENT_SECRET"
            ]
        );
        let text = err.to_string();
        assert!(text.starts_with("auth provider configuration is invalid (3 problems):"));
        assert!(text.contains("GIT_HUB_CLIENT_SECRET: missing (or GIT_HUB_CLIENT_SECRET_FILE)"));
        assert!(!text.contains("very-secret-id"));
    }

    #[tokio::test]
    async fn adapter_errors_never_echo_values() {
        // Each case trips a different adapter-level check; the marker must never reach Display.
        let base = [
            ("KEYCLOAK_CLIENT_ID", "kc"),
            ("GIT_HUB_CLIENT_ID", "gh"),
            ("GIT_HUB_CLIENT_SECRET", "LEAKSECRET"),
        ];
        let cases: &[(&str, &str)] = &[
            ("KEYCLOAK_ISSUER", "not a url LEAKMARK"),
            ("KEYCLOAK_ISSUER", "ftp://leakmark.example/realms/x"),
            ("KEYCLOAK_ISSUER", "http://leakmark.example/realms/x"),
            ("KEYCLOAK_CLAIMS_PRESET", "LEAKMARK"),
            ("GIT_HUB_REDIRECT_URL", "http://leakmark.example/cb"),
        ];
        for (key, value) in cases {
            let mut pairs = base.to_vec();
            if !key.ends_with("_ISSUER") {
                pairs.push(("KEYCLOAK_ISSUER", "https://idp.example/realms/x"));
            }
            pairs.push((key, value));
            pairs.push((
                "KEYCLOAK_ENABLED",
                if key.starts_with("GIT_HUB") {
                    "false"
                } else {
                    "true"
                },
            ));
            if key.starts_with("KEYCLOAK") {
                pairs.push(("GIT_HUB_ENABLED", "false"));
            }
            let Err(err) = load::<KcGh>(&env(&pairs), &origin()).await else {
                panic!("{key}={value} accepted");
            };
            let text = err.to_string().to_lowercase();
            assert!(!text.contains("leakmark"), "{key}: {text}");
            assert!(!text.contains("leaksecret"), "{key}: {text}");
            if let ProviderLoadError::Config(p) = &err {
                assert!(
                    p.iter()
                        .all(|p| !p.reason.to_lowercase().contains("leakmark"))
                );
            }
        }
    }

    #[tokio::test]
    async fn disabled_providers_are_not_checked_and_all_disabled_is_an_error() {
        let lookup = env(&[
            ("KEYCLOAK_ENABLED", "false"),
            ("GIT_HUB_ENABLED", "0"),
            ("PASSKEYS_ENABLED", "no"),
        ]);
        let err = load::<KcGh>(&lookup, &origin()).await.unwrap_err();
        assert!(matches!(err, ProviderLoadError::NoneEnabled), "{err}");

        let lookup = env(&[("KEYCLOAK_ENABLED", "false"), ("GIT_HUB_ENABLED", "false")]);
        let loaded = load::<KcGh>(&lookup, &origin()).await.unwrap();
        assert!(loaded.passkeys);
        assert_eq!(loaded.redirect_providers().count(), 0);

        let bad = env(&[("KEYCLOAK_ENABLED", "maybe")]);
        let ProviderLoadError::Config(p) = load::<KcGh>(&bad, &origin()).await.unwrap_err() else {
            panic!()
        };
        assert_eq!(p[0].var, "KEYCLOAK_ENABLED");
    }

    #[tokio::test]
    async fn hand_written_bad_declarations_are_rejected() {
        struct Dup;
        impl Declaration for Dup {
            const SPECS: &'static [ProviderSpec] = &[KcGh::SPECS[1], KcGh::SPECS[1]];
        }
        let err = load::<Dup>(&env(&[]), &origin()).await.unwrap_err();
        assert!(matches!(err, ProviderLoadError::InvalidSpec(_)), "{err}");
    }

    #[test]
    fn overlay_defaults_redirects_and_aliases_the_issuer() {
        let base = env(&[("KEYCLOAK_ISSUER_URL", "https://kc.example/realms/x")]);
        let kc = &KcGh::SPECS[0];
        let one = Overlay::new(&base, kc, &origin(), false);
        assert_eq!(
            one.get("KEYCLOAK_REDIRECT_URL").unwrap(),
            "https://app.example/auth/callback"
        );
        assert_eq!(
            one.get("KEYCLOAK_ISSUER").unwrap(),
            "https://kc.example/realms/x"
        );
        assert_eq!(one.get("KEYCLOAK_CLAIMS_PRESET").unwrap(), "keycloak");
        let several = Overlay::new(&base, kc, &origin(), true);
        assert_eq!(
            several.get("KEYCLOAK_REDIRECT_URL").unwrap(),
            "https://app.example/auth/keycloak/callback"
        );
        // An explicit value beats the default.
        let set = env(&[("KEYCLOAK_REDIRECT_URL", "https://x.example/cb")]);
        let o = Overlay::new(&set, kc, &origin(), true);
        assert_eq!(
            o.get("KEYCLOAK_REDIRECT_URL").unwrap(),
            "https://x.example/cb"
        );

        let google = ProviderSpec {
            id: "google",
            display_name: "Google",
            kind: ProviderKind::Oidc {
                preset: OidcPreset::Google,
            },
        };
        let spoof = env(&[("GOOGLE_ISSUER", "https://evil.example")]);
        let g = Overlay::new(&spoof, &google, &origin(), false);
        assert_eq!(g.get("GOOGLE_ISSUER").unwrap(), GOOGLE_ISSUER);
        // The google preset (verified email only, email scopes) is the default.
        assert_eq!(g.get("GOOGLE_CLAIMS_PRESET").unwrap(), "google");
    }
}
