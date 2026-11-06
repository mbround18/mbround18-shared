//! `InstallationTokens`: one app JWT per mint, one installation token per installation, cached
//! until shortly before GitHub expires it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use mbr_testkit::Clock;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION};
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Mutex as AsyncMutex;

use crate::{AppJwt, GitHubAppConfig, GitHubAppError};

/// Per-request timeout against GitHub.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// A cached token is replaced this long before GitHub's `expires_at`.
pub const REFRESH_MARGIN: Duration = Duration::from_mins(5);
const API_VERSION: &str = "2022-11-28";

struct Cached {
    token: SecretString,
    expires_at: SystemTime,
}

type Slot = Arc<AsyncMutex<Option<Cached>>>;

/// Mints and caches installation access tokens.
///
/// Concurrent callers for the same installation share one mint: the first holds the slot while
/// GitHub answers, the rest wait and read the result. A failed mint leaves any still-valid cached
/// token in place.
pub struct InstallationTokens {
    client: reqwest::Client,
    cfg: GitHubAppConfig,
    jwt: AppJwt,
    clock: Arc<dyn Clock>,
    slots: Mutex<HashMap<u64, Slot>>,
    owners: Mutex<HashMap<String, u64>>,
}

impl std::fmt::Debug for InstallationTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallationTokens")
            .field("app_id", &self.cfg.app_id)
            .field("api_url", &self.cfg.api_url.as_str())
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    token: String,
    expires_at: String,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
}

impl InstallationTokens {
    /// Parse the key and build the HTTP client: [`TIMEOUT`], no redirects, requests only ever
    /// go to `cfg.api_url`.
    ///
    /// # Errors
    /// [`GitHubAppError::Key`] for a bad PEM; [`GitHubAppError::Config`] if the TLS backend
    /// cannot be initialised.
    pub fn new(cfg: GitHubAppConfig, clock: Arc<dyn Clock>) -> Result<Self, GitHubAppError> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("mbr-github-app/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| GitHubAppError::Config(format!("http client: {e}")))?;
        Self::with_client(cfg, clock, client)
    }

    /// As [`Self::new`] with a caller-built client (proxies, custom roots).
    ///
    /// # Errors
    /// [`GitHubAppError::Key`] for a bad PEM.
    pub fn with_client(
        cfg: GitHubAppConfig,
        clock: Arc<dyn Clock>,
        client: reqwest::Client,
    ) -> Result<Self, GitHubAppError> {
        let jwt = AppJwt::from_config(&cfg)?;
        Ok(Self {
            client,
            cfg,
            jwt,
            clock,
            slots: Mutex::new(HashMap::new()),
            owners: Mutex::new(HashMap::new()),
        })
    }

    /// The configuration this instance was built from.
    #[must_use]
    pub const fn config(&self) -> &GitHubAppConfig {
        &self.cfg
    }

    /// A fresh app JWT (for the few `/app/*` endpoints that take one directly).
    ///
    /// # Errors
    /// [`GitHubAppError::Key`] when signing fails.
    pub fn app_jwt(&self) -> Result<SecretString, GitHubAppError> {
        self.jwt.mint(self.clock.as_ref())
    }

    /// A token for `installation_id`, minted on first use and again within [`REFRESH_MARGIN`]
    /// of expiry.
    ///
    /// # Errors
    /// [`GitHubAppError::Upstream`] when GitHub is unreachable, answers 5xx or rejects the app
    /// JWT with 401; [`GitHubAppError::Api`] for other non-success statuses.
    pub async fn token(&self, installation_id: u64) -> Result<SecretString, GitHubAppError> {
        let slot = self.slot(installation_id);
        let mut guard = slot.lock().await;
        let now = self.clock.now();
        if let Some(cached) = guard.as_ref()
            && Self::fresh(cached, now)
        {
            return Ok(cached.token.clone());
        }
        let minted = self.mint(installation_id).await?;
        let token = minted.token.clone();
        *guard = Some(minted);
        drop(guard);
        Ok(token)
    }

    /// A token for the installation configured as `GITHUB_APP_INSTALLATION_ID`.
    ///
    /// # Errors
    /// [`GitHubAppError::Config`] when none is configured; otherwise as [`Self::token`].
    pub async fn default_token(&self) -> Result<SecretString, GitHubAppError> {
        let id = self.cfg.installation_id.ok_or_else(|| {
            GitHubAppError::Config("GITHUB_APP_INSTALLATION_ID is not set".to_owned())
        })?;
        self.token(id).await
    }

    /// A token for the app's installation on `owner` (an org or a user).
    ///
    /// # Errors
    /// As [`Self::installation_for_owner`] and [`Self::token`].
    pub async fn token_for_owner(&self, owner: &str) -> Result<SecretString, GitHubAppError> {
        let id = self.installation_for_owner(owner).await?;
        self.token(id).await
    }

    /// Look up (and remember) the installation id for `owner`: `GET /orgs/{owner}/installation`,
    /// then `GET /users/{owner}/installation` when the first is 404.
    ///
    /// # Errors
    /// [`GitHubAppError::Api`] with status 404 when the app is not installed for `owner`;
    /// transport and 401/5xx as [`GitHubAppError::Upstream`].
    pub async fn installation_for_owner(&self, owner: &str) -> Result<u64, GitHubAppError> {
        if let Some(id) = self
            .owners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(owner)
        {
            return Ok(*id);
        }
        if owner.is_empty()
            || !owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(GitHubAppError::Config(
                "owner must be a GitHub login (alphanumeric and '-')".to_owned(),
            ));
        }
        let jwt = self.app_jwt()?;
        let mut last = None;
        for kind in ["orgs", "users"] {
            let url = self.cfg.endpoint(&format!("{kind}/{owner}/installation"))?;
            let res = self
                .client
                .get(url)
                .header(AUTHORIZATION, format!("Bearer {}", jwt.expose_secret()))
                .header(ACCEPT, "application/vnd.github+json")
                .header("x-github-api-version", API_VERSION)
                .send()
                .await
                .map_err(GitHubAppError::upstream)?;
            match Self::check(res.status()) {
                Ok(()) => {
                    let body: Installation = res.json().await.map_err(GitHubAppError::upstream)?;
                    self.owners
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(owner.to_owned(), body.id);
                    return Ok(body.id);
                }
                Err(GitHubAppError::Api { status: 404 }) => {
                    last = Some(GitHubAppError::Api { status: 404 });
                }
                Err(e) => return Err(e),
            }
        }
        Err(last.unwrap_or(GitHubAppError::Api { status: 404 }))
    }

    /// Forget the cached token for `installation_id` (after GitHub answered 401 with it).
    pub async fn invalidate(&self, installation_id: u64) {
        let slot = self.slot(installation_id);
        *slot.lock().await = None;
    }

    fn slot(&self, installation_id: u64) -> Slot {
        Arc::clone(
            self.slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(installation_id)
                .or_default(),
        )
    }

    fn fresh(cached: &Cached, now: SystemTime) -> bool {
        cached
            .expires_at
            .checked_sub(REFRESH_MARGIN)
            .is_some_and(|deadline| deadline > now)
    }

    async fn mint(&self, installation_id: u64) -> Result<Cached, GitHubAppError> {
        let span = tracing::debug_span!("github.installation_token", installation_id);
        let _enter = span.enter();
        let jwt = self.app_jwt()?;
        let url = self.cfg.endpoint(&format!(
            "app/installations/{installation_id}/access_tokens"
        ))?;
        let res = self
            .client
            .post(url)
            .header(AUTHORIZATION, format!("Bearer {}", jwt.expose_secret()))
            .header(ACCEPT, "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .send()
            .await
            .map_err(GitHubAppError::upstream)?;
        Self::check(res.status())?;
        let body: TokenResponse = res.json().await.map_err(GitHubAppError::upstream)?;
        let expires_at = OffsetDateTime::parse(&body.expires_at, &Rfc3339)
            .map(SystemTime::from)
            .map_err(GitHubAppError::upstream)?;
        tracing::debug!(installation_id, "minted installation token");
        Ok(Cached {
            token: SecretString::from(body.token),
            expires_at,
        })
    }

    fn check(status: StatusCode) -> Result<(), GitHubAppError> {
        if status.is_success() {
            return Ok(());
        }
        if status == StatusCode::UNAUTHORIZED || status.is_server_error() {
            tracing::warn!(
                status = status.as_u16(),
                "github rejected the app jwt or failed"
            );
            return Err(GitHubAppError::Upstream(
                format!("github responded {}", status.as_u16()).into(),
            ));
        }
        Err(GitHubAppError::Api {
            status: status.as_u16(),
        })
    }
}
