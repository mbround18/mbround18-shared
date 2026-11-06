//! Bearer access tokens for APIs and MCP servers: audience is the resource URL, scopes come
//! from `scope`/`scp`, failures render an OAuth 2.1 `WWW-Authenticate` challenge.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mbr_auth_core::Claims;
use mbr_testkit::Clock;
use secrecy::SecretString;
use serde_json::Value;
use url::Url;

use crate::verify::{audiences, check_issuer, check_times, decode_signed, require};
use crate::{JwksCache, JwksFetch, JwtError, MAX_LEEWAY};

/// What an access token must say.
#[derive(Debug, Clone)]
pub struct AccessTokenConfig {
    /// Expected `iss`, compared without a trailing slash.
    pub issuer: Url,
    /// The protected resource; `aud` must contain it (with or without the trailing slash).
    pub resource: Url,
    /// Where clients find the resource's OAuth metadata (RFC 9728), named in every challenge.
    pub resource_metadata: Url,
    /// Scopes every token must carry.
    pub required_scopes: Vec<String>,
    /// Tolerated clock skew (default 60 s, at most [`MAX_LEEWAY`]).
    pub leeway: Duration,
}

impl AccessTokenConfig {
    /// Defaults: no required scopes, 60 s leeway, metadata at
    /// `<resource>/.well-known/oauth-protected-resource`.
    #[must_use]
    pub fn new(issuer: Url, resource: Url) -> Self {
        let mut resource_metadata = resource.clone();
        resource_metadata.set_path("/.well-known/oauth-protected-resource");
        resource_metadata.set_query(None);
        resource_metadata.set_fragment(None);
        Self {
            issuer,
            resource,
            resource_metadata,
            required_scopes: Vec::new(),
            leeway: Duration::from_secs(60),
        }
    }

    /// Scopes every token must carry.
    #[must_use]
    pub fn required_scopes<I, S>(mut self, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.required_scopes = scopes.into_iter().map(Into::into).collect();
        self
    }

    /// Override the metadata URL named in challenges.
    #[must_use]
    pub fn resource_metadata(mut self, url: Url) -> Self {
        self.resource_metadata = url;
        self
    }

    /// Override the leeway.
    #[must_use]
    pub const fn leeway(mut self, leeway: Duration) -> Self {
        self.leeway = leeway;
        self
    }
}

/// What a verified access token established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessClaims {
    /// `sub`.
    pub subject: String,
    /// Union of `scope` and `scp`.
    pub scopes: BTreeSet<String>,
    /// `azp`, else `client_id`.
    pub client_id: Option<String>,
    /// `exp`.
    pub expires_at: SystemTime,
    /// Every claim, for anything above.
    pub raw: Claims,
}

impl AccessClaims {
    /// Whether every scope in `required` is present.
    pub fn has_scopes<'a>(&self, required: impl IntoIterator<Item = &'a str>) -> bool {
        required.into_iter().all(|s| self.scopes.contains(s))
    }
}

/// Verifies bearer access tokens per `contracts/verifiers.md`.
pub struct AccessTokenVerifier<F> {
    cache: Arc<JwksCache<F>>,
    cfg: AccessTokenConfig,
    clock: Arc<dyn Clock>,
    /// `resource` without a trailing slash, precomputed for `aud` comparison.
    resource_trimmed: String,
}

impl<F> std::fmt::Debug for AccessTokenVerifier<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessTokenVerifier")
            .field("issuer", &self.cfg.issuer)
            .field("resource", &self.cfg.resource)
            .field("required_scopes", &self.cfg.required_scopes)
            .finish_non_exhaustive()
    }
}

impl<F: JwksFetch> AccessTokenVerifier<F> {
    /// Build a verifier over a shared cache.
    ///
    /// # Errors
    /// [`JwtError::Config`] when `leeway` exceeds [`MAX_LEEWAY`].
    pub fn new(
        cfg: AccessTokenConfig,
        cache: Arc<JwksCache<F>>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, JwtError> {
        if cfg.leeway > MAX_LEEWAY {
            return Err(JwtError::Config(format!(
                "leeway {}s exceeds the {}s maximum",
                cfg.leeway.as_secs(),
                MAX_LEEWAY.as_secs()
            )));
        }
        let resource_trimmed = cfg.resource.as_str().trim_end_matches('/').to_owned();
        Ok(Self {
            cache,
            cfg,
            clock,
            resource_trimmed,
        })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &AccessTokenConfig {
        &self.cfg
    }

    /// The key cache.
    #[must_use]
    pub const fn cache(&self) -> &Arc<JwksCache<F>> {
        &self.cache
    }

    /// Verify `bearer` and return what it grants.
    ///
    /// # Errors
    /// [`JwtError::Invalid`] with the contract's reason; [`JwtError::Forbidden`] when a required
    /// scope is missing; [`JwtError::JwksUnavailable`] when no key set could ever be fetched.
    pub async fn verify(&self, bearer: &SecretString) -> Result<AccessClaims, JwtError> {
        let claims = decode_signed(&self.cache, bearer).await?;
        require(&claims, &["exp", "iss", "aud", "sub"])?;
        check_issuer(&claims, self.cfg.issuer.as_str())?;
        let auds = audiences(&claims);
        if !auds
            .iter()
            .any(|a| *a == self.cfg.resource.as_str() || *a == self.resource_trimmed)
        {
            return Err(JwtError::Invalid("audience"));
        }
        check_times(&claims, self.clock.now(), self.cfg.leeway)?;
        let scopes = scopes_of(&claims);
        if let Some(missing) = self
            .cfg
            .required_scopes
            .iter()
            .find(|s| !scopes.contains(s.as_str()))
        {
            tracing::debug!(target: "mbr_auth_jwt", scope = %missing, "access token lacks a required scope");
            return Err(JwtError::Forbidden("insufficient_scope"));
        }
        let subject = claims
            .get("sub")
            .and_then(Value::as_str)
            .ok_or(JwtError::Invalid("missing_claim"))?
            .to_owned();
        let client_id = ["azp", "client_id"]
            .iter()
            .find_map(|k| claims.get(*k).and_then(Value::as_str))
            .map(str::to_owned);
        let exp = claims
            .get("exp")
            .and_then(Value::as_u64)
            .ok_or(JwtError::Invalid("malformed"))?;
        Ok(AccessClaims {
            subject,
            scopes,
            client_id,
            expires_at: UNIX_EPOCH + Duration::from_secs(exp),
            raw: claims,
        })
    }

    /// The `WWW-Authenticate` value for `failure` (`None` means no token was presented).
    ///
    /// Every value names `resource_metadata`; a presented-but-rejected token adds
    /// `error="invalid_token"` and the reason, a scope failure adds `error="insufficient_scope"`
    /// and the required scopes. Nothing from the token is ever echoed.
    #[must_use]
    pub fn challenge(&self, failure: Option<&JwtError>) -> String {
        let metadata = &self.cfg.resource_metadata;
        match failure {
            Some(JwtError::Invalid(reason)) => format!(
                "Bearer resource_metadata=\"{metadata}\", error=\"invalid_token\", error_description=\"{reason}\""
            ),
            Some(JwtError::Forbidden(_)) => format!(
                "Bearer resource_metadata=\"{metadata}\", error=\"insufficient_scope\", scope=\"{}\"",
                self.cfg.required_scopes.join(" ")
            ),
            _ => format!("Bearer resource_metadata=\"{metadata}\""),
        }
    }
}

/// Union of `scope` and `scp`, each a space-separated string or an array of strings.
fn scopes_of(claims: &Claims) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for name in ["scope", "scp"] {
        match claims.get(name) {
            Some(Value::String(s)) => out.extend(s.split_whitespace().map(str::to_owned)),
            Some(Value::Array(items)) => out.extend(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .flat_map(str::split_whitespace)
                    .map(str::to_owned),
            ),
            _ => {}
        }
    }
    out
}
