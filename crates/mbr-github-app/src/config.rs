//! `GitHubAppConfig`: app id, private key, optional default installation and API origin.

use mbr_config::{Lookup, Resolver};
use secrecy::{ExposeSecret as _, SecretBox};
use url::Url;

use crate::GitHubAppError;

/// GitHub.com's REST origin.
pub const DEFAULT_API_URL: &str = "https://api.github.com";

/// What the app needs to authenticate.
pub struct GitHubAppConfig {
    /// The App ID (or client id) GitHub shows on the app's settings page.
    pub app_id: u64,
    /// The RSA private key PEM GitHub generated for the app.
    pub private_key: SecretBox<Vec<u8>>,
    /// An installation to use when the caller names none.
    pub installation_id: Option<u64>,
    /// The REST origin; [`DEFAULT_API_URL`] or a GitHub Enterprise Server `https://host/api/v3`.
    pub api_url: Url,
}

impl std::fmt::Debug for GitHubAppConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubAppConfig")
            .field("app_id", &self.app_id)
            .field("installation_id", &self.installation_id)
            .field("api_url", &self.api_url.as_str())
            .finish_non_exhaustive()
    }
}

impl GitHubAppConfig {
    /// A configuration for `app_id` signing with `private_key`, against [`DEFAULT_API_URL`].
    ///
    /// # Errors
    /// [`GitHubAppError::Config`] when the PEM is empty.
    pub fn new(app_id: u64, private_key: SecretBox<Vec<u8>>) -> Result<Self, GitHubAppError> {
        if private_key.expose_secret().is_empty() {
            return Err(GitHubAppError::Config(
                "GITHUB_APP_PRIVATE_KEY is empty".to_owned(),
            ));
        }
        let api_url = Url::parse(DEFAULT_API_URL)
            .map_err(|e| GitHubAppError::Config(format!("default api url: {e}")))?;
        Ok(Self {
            app_id,
            private_key,
            installation_id: None,
            api_url,
        })
    }

    /// Read the configuration from the environment:
    ///
    /// | Variable | Meaning |
    /// |---|---|
    /// | `GITHUB_APP_ID` | required, numeric |
    /// | `GITHUB_APP_PRIVATE_KEY` (`_FILE`, `_BASE64`) | required, RSA PEM |
    /// | `GITHUB_APP_INSTALLATION_ID` | optional, numeric |
    /// | `GITHUB_API_URL` | optional, default [`DEFAULT_API_URL`] |
    ///
    /// # Errors
    /// [`GitHubAppError::Config`] naming the variable that is missing or malformed.
    pub fn from_env(lookup: &impl Lookup) -> Result<Self, GitHubAppError> {
        let r = Resolver::from_lookup(lookup);
        let app_id = r.parse::<u64>("GITHUB_APP_ID")?;
        let pem = r.secret("GITHUB_APP_PRIVATE_KEY")?;
        let key = SecretBox::new(Box::new(pem.expose_secret().as_bytes().to_vec()));
        let mut cfg = Self::new(app_id, key)?;
        cfg.installation_id = r.parse_opt::<u64>("GITHUB_APP_INSTALLATION_ID")?;
        if let Some(url) = r.string_opt("GITHUB_API_URL")? {
            let url = Url::parse(&url)
                .map_err(|e| GitHubAppError::Config(format!("GITHUB_API_URL: {e}")))?;
            cfg = cfg.api_url(url)?;
        }
        Ok(cfg)
    }

    /// Talk to `url` instead of GitHub.com. Must be `https`, except `http` on a loopback host
    /// for tests. A trailing slash is dropped.
    ///
    /// # Errors
    /// [`GitHubAppError::Config`] for any other scheme, a URL with a query or fragment, or one
    /// without a host.
    pub fn api_url(mut self, mut url: Url) -> Result<Self, GitHubAppError> {
        let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        match url.scheme() {
            "https" => {}
            "http" if loopback => {}
            other => {
                return Err(GitHubAppError::Config(format!(
                    "GITHUB_API_URL: scheme {other} is not allowed"
                )));
            }
        }
        if url.host_str().is_none() || url.query().is_some() || url.fragment().is_some() {
            return Err(GitHubAppError::Config(
                "GITHUB_API_URL must be an origin with an optional path".to_owned(),
            ));
        }
        let trimmed = url.path().trim_end_matches('/').to_owned();
        url.set_path(&trimmed);
        self.api_url = url;
        Ok(self)
    }

    /// Use `id` when the caller names no installation.
    #[must_use]
    pub const fn installation_id(mut self, id: u64) -> Self {
        self.installation_id = Some(id);
        self
    }

    /// `{api_url}/{path}` with `path` relative (no leading slash needed).
    pub(crate) fn endpoint(&self, path: &str) -> Result<Url, GitHubAppError> {
        let joined = format!("{}/{}", self.api_url.as_str().trim_end_matches('/'), path);
        Url::parse(&joined).map_err(|e| GitHubAppError::Config(format!("api endpoint: {e}")))
    }
}
