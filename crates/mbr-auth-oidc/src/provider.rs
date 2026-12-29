//! `OidcProvider`: the `IdentityProvider` implementation.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_auth_core::claims::map_identity;
use mbr_auth_core::{
    AuthError, Claims, IdentityProvider, PendingLogin, RefreshError, VerifiedIdentity, pkce,
};
use mbr_auth_jwt::{IdTokenConfig, IdTokenVerifier, JwksCache, JwksConfig};
use mbr_testkit::Clock;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use tracing::Instrument as _;
use url::Url;

use crate::{HttpError, OidcConfig, OidcError, OriginLockedClient, ProviderMetadata};

/// An OIDC relying party for one issuer.
pub struct OidcProvider {
    cfg: OidcConfig,
    metadata: ProviderMetadata,
    http: OriginLockedClient,
    verifier: IdTokenVerifier<OriginLockedClient>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for OidcProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcProvider")
            .field("issuer", &self.cfg.issuer_str())
            .field("client_id", &self.cfg.client_id)
            .field("metadata", &self.metadata)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

impl OidcProvider {
    /// Build the client, resolve the endpoints (one discovery request, or none in manual mode)
    /// and prepare the verifier. The JWKS is fetched lazily on the first token.
    ///
    /// # Errors
    /// [`OidcError::Config`] for a bad CA file or leeway; [`OidcError::Discovery`] when the
    /// discovery document cannot be fetched, parsed, or names another issuer.
    pub async fn discover(cfg: OidcConfig, clock: Arc<dyn Clock>) -> Result<Self, OidcError> {
        let http = OriginLockedClient::new(&cfg.issuer, cfg.ca_file.as_deref(), cfg.origin_locked)?
            .allow_origins(cfg.allowed_origins.iter().map(url::Url::origin));
        let metadata = ProviderMetadata::resolve(&cfg, &http).await?;
        let issuer = cfg.issuer_str().to_owned();
        let cache = Arc::new(JwksCache::new(
            JwksConfig::new(metadata.jwks_uri.clone(), issuer.clone()),
            http.clone(),
            Arc::clone(&clock),
        ));
        let verifier = IdTokenVerifier::new(
            IdTokenConfig::new(issuer, cfg.client_id.clone()).leeway(cfg.leeway),
            cache,
            Arc::clone(&clock),
        )?;
        Ok(Self {
            cfg,
            metadata,
            http,
            verifier,
            clock,
        })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &OidcConfig {
        &self.cfg
    }

    /// The resolved endpoints.
    #[must_use]
    pub const fn metadata(&self) -> &ProviderMetadata {
        &self.metadata
    }

    /// The ID-token verifier (shares its JWKS cache with this provider).
    #[must_use]
    pub const fn verifier(&self) -> &IdTokenVerifier<OriginLockedClient> {
        &self.verifier
    }

    async fn token_request(&self, params: &[(&str, &str)]) -> Result<TokenResponse, OidcError> {
        let basic = self
            .cfg
            .client_secret
            .as_ref()
            .map(|s| (self.cfg.client_id.as_str(), s));
        let body = self
            .http
            .post_form(&self.metadata.token_endpoint, params, basic)
            .await
            .map_err(|e| match e {
                HttpError::Status { status, .. } if (400..500).contains(&status) => {
                    OidcError::Rejected(e.oauth_error().unwrap_or_else(|| "invalid_grant".into()))
                }
                other => OidcError::exchange(other),
            })?;
        serde_json::from_slice(&body).map_err(|e| OidcError::exchange(HttpError::Json(e)))
    }

    fn expires_at(&self, expires_in: u64) -> SystemTime {
        self.clock.now() + Duration::from_secs(expires_in)
    }

    /// Claims from the `UserInfo` endpoint, for issuers whose refresh grant carries no ID token.
    async fn userinfo_claims(&self, access_token: &str) -> Result<Claims, RefreshError> {
        let Some(userinfo) = &self.metadata.userinfo_endpoint else {
            return Err(RefreshError::Rejected);
        };
        let access = SecretString::from(access_token);
        let value = self
            .http
            .get_json_bearer(userinfo, &access)
            .await
            .map_err(|e| match e {
                HttpError::Status { status, .. } if (400..500).contains(&status) => {
                    RefreshError::Rejected
                }
                other => RefreshError::transient(other),
            })?;
        match value {
            serde_json::Value::Object(map) => Ok(map),
            _ => Err(RefreshError::Rejected),
        }
    }

    fn verified(
        &self,
        claims: &Claims,
        tokens: TokenResponse,
    ) -> Result<VerifiedIdentity, AuthError> {
        let mut identity = map_identity(claims, self.cfg.issuer_str(), &self.cfg.claims)?;
        if self.cfg.require_verified_email
            && claims.get("email_verified") != Some(&serde_json::Value::Bool(true))
        {
            identity.email = None;
        }
        if !self.cfg.allowed_hosted_domains.is_empty() {
            let hd = claims.get("hd").and_then(serde_json::Value::as_str);
            let allowed = hd.is_some_and(|hd| {
                self.cfg
                    .allowed_hosted_domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(hd))
            });
            if !allowed {
                return Err(AuthError::NotAMember);
            }
        }
        Ok(VerifiedIdentity {
            identity,
            id_token: tokens.id_token.map(SecretString::from),
            access_token: SecretString::from(tokens.access_token),
            refresh_token: tokens.refresh_token.map(SecretString::from),
            expires_at: tokens.expires_in.map(|secs| self.expires_at(secs)),
        })
    }

    async fn exchange_inner(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> Result<VerifiedIdentity, AuthError> {
        let redirect = self.cfg.redirect_url.to_string();
        let tokens = self
            .token_request(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &redirect),
                ("code_verifier", pending.pkce_verifier.expose()),
                ("client_id", &self.cfg.client_id),
            ])
            .await?;
        let id_token = tokens
            .id_token
            .as_deref()
            .map(SecretString::from)
            .ok_or_else(|| AuthError::InvalidToken("missing_id_token".into()))?;
        let claims = self
            .verifier
            .verify(&id_token, &pending.nonce)
            .await
            .map_err(OidcError::from)?;
        self.verified(&claims, tokens)
    }

    async fn refresh_inner(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError> {
        let tokens = self
            .token_request(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", token.expose_secret()),
                ("client_id", &self.cfg.client_id),
            ])
            .await
            .map_err(|e| match e {
                OidcError::Exchange(src) => RefreshError::Transient(src),
                _ => RefreshError::Rejected,
            })?;
        let claims = if let Some(id_token) = tokens.id_token.as_deref() {
            self.verifier
                .verify_refreshed(&SecretString::from(id_token))
                .await
                .map_err(|e| match e {
                    mbr_auth_jwt::JwtError::JwksUnavailable(src) => RefreshError::Transient(src),
                    _ => RefreshError::Rejected,
                })?
        } else {
            self.userinfo_claims(&tokens.access_token).await?
        };
        self.verified(&claims, tokens)
            .map_err(|_| RefreshError::Rejected)
    }
}

impl IdentityProvider for OidcProvider {
    fn name(&self) -> &'static str {
        "oidc"
    }

    fn issuer(&self) -> &str {
        self.cfg.issuer_str()
    }

    fn authorization_url(&self, pending: &PendingLogin) -> Url {
        let mut url = self.metadata.authorization_endpoint.clone();
        let scope = self.cfg.scopes.join(" ");
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code")
                .append_pair("client_id", &self.cfg.client_id)
                .append_pair("redirect_uri", self.cfg.redirect_url.as_str())
                .append_pair("scope", &scope)
                .append_pair("state", &pending.state)
                .append_pair("nonce", &pending.nonce)
                .append_pair("code_challenge", pending.pkce_verifier.challenge().as_str())
                .append_pair("code_challenge_method", pkce::METHOD);
            if self.cfg.silent_reauth && wants_silent(&pending.return_to) {
                q.append_pair("prompt", "none");
            }
        }
        url
    }

    async fn exchange(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> Result<VerifiedIdentity, AuthError> {
        let span = tracing::info_span!(
            "auth.exchange",
            auth.provider = "oidc",
            auth.issuer = %self.cfg.issuer_str(),
        );
        self.exchange_inner(code, pending).instrument(span).await
    }

    async fn refresh(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError> {
        let span = tracing::info_span!(
            "auth.refresh",
            auth.provider = "oidc",
            auth.issuer = %self.cfg.issuer_str(),
        );
        self.refresh_inner(token).instrument(span).await
    }

    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url> {
        let mut url = self.metadata.end_session_endpoint.clone()?;
        {
            let mut q = url.query_pairs_mut();
            if let Some(hint) = &verified.id_token {
                q.append_pair("id_token_hint", hint.expose_secret());
            }
            q.append_pair("post_logout_redirect_uri", post_logout_redirect.as_str())
                .append_pair("client_id", &self.cfg.client_id);
        }
        Some(url)
    }
}

/// Whether `return_to`'s query carries `silent=1`.
fn wants_silent(return_to: &str) -> bool {
    return_to.split_once('?').map(|(_, q)| q).is_some_and(|q| {
        url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == "silent" && v == "1")
    })
}
