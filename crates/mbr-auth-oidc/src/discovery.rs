//! Provider metadata: discovered once, or given.

use serde::Deserialize;
use url::Url;

use crate::config::Endpoints;
use crate::{OidcConfig, OidcError, OriginLockedClient};

/// The endpoints the adapter uses; a subset of the discovery document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderMetadata {
    /// `issuer`, exactly as the provider states it.
    pub issuer: String,
    /// `authorization_endpoint`.
    pub authorization_endpoint: Url,
    /// `token_endpoint`.
    pub token_endpoint: Url,
    /// `jwks_uri`.
    pub jwks_uri: Url,
    /// `end_session_endpoint`.
    pub end_session_endpoint: Option<Url>,
    /// `userinfo_endpoint`.
    pub userinfo_endpoint: Option<Url>,
}

#[derive(Deserialize)]
struct Document {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
    jwks_uri: Url,
    #[serde(default)]
    end_session_endpoint: Option<Url>,
    #[serde(default)]
    userinfo_endpoint: Option<Url>,
}

#[derive(Debug, thiserror::Error)]
enum DiscoveryError {
    #[error("{0}")]
    Http(#[from] crate::HttpError),
    #[error("discovery document is malformed: {0}")]
    Malformed(#[source] serde_json::Error),
    #[error("discovery document names issuer {found:?}, configured {expected:?}")]
    IssuerMismatch { found: String, expected: String },
}

impl ProviderMetadata {
    /// Resolve `cfg.endpoints`: fetch and validate the discovery document, or take the manual
    /// endpoints as given.
    ///
    /// # Errors
    /// [`OidcError::Discovery`] on transport failure, a malformed document or an issuer mismatch.
    pub async fn resolve(cfg: &OidcConfig, http: &OriginLockedClient) -> Result<Self, OidcError> {
        match &cfg.endpoints {
            Endpoints::Manual {
                authorization,
                token,
                jwks,
                end_session,
                userinfo,
            } => Ok(Self {
                issuer: cfg.issuer_str().to_owned(),
                authorization_endpoint: authorization.clone(),
                token_endpoint: token.clone(),
                jwks_uri: jwks.clone(),
                end_session_endpoint: end_session.clone(),
                userinfo_endpoint: userinfo.clone(),
            }),
            Endpoints::Discover => Self::discover(cfg, http)
                .await
                .map_err(OidcError::discovery),
        }
    }

    async fn discover(cfg: &OidcConfig, http: &OriginLockedClient) -> Result<Self, DiscoveryError> {
        let url = discovery_url(&cfg.issuer);
        let doc: Document = serde_json::from_value(http.get_json(&url).await?)
            .map_err(DiscoveryError::Malformed)?;
        let expected = cfg.issuer_str();
        if doc.issuer.trim_end_matches('/') != expected {
            return Err(DiscoveryError::IssuerMismatch {
                found: doc.issuer,
                expected: expected.to_owned(),
            });
        }
        Ok(Self {
            issuer: doc.issuer,
            authorization_endpoint: doc.authorization_endpoint,
            token_endpoint: doc.token_endpoint,
            jwks_uri: doc.jwks_uri,
            end_session_endpoint: doc.end_session_endpoint,
            userinfo_endpoint: doc.userinfo_endpoint,
        })
    }
}

/// `<issuer>/.well-known/openid-configuration`, respecting an issuer path.
#[must_use]
pub(crate) fn discovery_url(issuer: &Url) -> Url {
    let mut url = issuer.clone();
    let path = format!(
        "{}/.well-known/openid-configuration",
        url.path().trim_end_matches('/')
    );
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    url
}
