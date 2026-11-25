//! GitHub OAuth-app login: `/login/oauth/*` for the grant, `/user`, `/user/emails` and
//! `/user/orgs` for the identity.

use std::time::Duration;

use mbr_auth_core::claims::map_identity;
use mbr_auth_core::{
    AuthError, Claims, ClaimsConfig, IdentityProvider, PendingLogin, RefreshError,
    VerifiedIdentity, pkce,
};
use mbr_config::Lookup;
use secrecy::SecretString;
use serde::Deserialize;
use serde_json::Value;
use tracing::Instrument as _;
use url::Url;

use crate::env::{Env, ensure_scope, id_string, require_https};
use crate::{HttpError, OAuthClient, OAuthError};

/// The issuer every GitHub identity carries, whatever API base is configured.
pub const GITHUB_ISSUER: &str = "https://github.com";
/// Default `scope`: profile and verified e-mails.
pub const DEFAULT_GITHUB_SCOPES: [&str; 2] = ["read:user", "user:email"];
const DEFAULT_OAUTH_URL: &str = "https://github.com";
const DEFAULT_API_URL: &str = "https://api.github.com";
/// The claim `map_memberships` writes the user's `/<org>` and `/<org>/<team>` groups into.
pub const GITHUB_GROUPS_CLAIM: &str = "github_groups";

/// GitHub adapter settings. Build with [`GitHubConfig::builder`] or [`GitHubConfig::from_env`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GitHubConfig {
    /// OAuth app client id.
    pub client_id: String,
    /// OAuth app client secret.
    pub client_secret: SecretString,
    /// Where GitHub sends the browser back; must match the app's registered callback.
    pub redirect_url: Url,
    /// Base of the OAuth endpoints (`https://github.com`, or a GHES host).
    pub oauth_url: Url,
    /// Base of the REST API (`https://api.github.com`, or `https://<ghes>/api/v3`).
    pub api_url: Url,
    /// Requested scopes.
    pub scopes: Vec<String>,
    /// Claim-to-identity mapping over the `/user` object. Default [`ClaimsConfig::generic`].
    pub claims: ClaimsConfig,
    /// When non-empty, only members of one of these organisations (by login) may log in.
    pub allowed_orgs: Vec<String>,
    /// Map organisations and teams onto groups `/<org>` and `/<org>/<team-slug>`; adds the
    /// `read:org` scope. Off by default: no extra scope and no extra API calls.
    pub map_memberships: bool,
    /// With `map_memberships`, keep only these organisations (by login); empty keeps all.
    pub membership_orgs: Vec<String>,
}

impl GitHubConfig {
    /// Start building.
    pub fn builder(
        client_id: impl Into<String>,
        client_secret: SecretString,
        redirect_url: Url,
    ) -> GitHubConfigBuilder {
        GitHubConfigBuilder {
            client_id: client_id.into(),
            client_secret,
            redirect_url,
            oauth_url: None,
            api_url: None,
            scopes: DEFAULT_GITHUB_SCOPES.map(str::to_owned).to_vec(),
            claims: ClaimsConfig::generic(),
            allowed_orgs: Vec::new(),
            map_memberships: false,
            membership_orgs: Vec::new(),
        }
    }

    /// Read `GITHUB_*` from `lookup`; the redirect URL defaults to `<public_origin>/auth/callback`.
    ///
    /// # Errors
    /// [`OAuthError::Config`] naming the offending variable.
    pub fn from_env(lookup: &impl Lookup, public_origin: &Url) -> Result<Self, OAuthError> {
        Self::from_env_prefixed(lookup, "GITHUB", public_origin)
    }

    /// As [`Self::from_env`] with another variable prefix.
    ///
    /// Variables: `_CLIENT_ID`, `_CLIENT_SECRET` (`_FILE`/`_BASE64` too), `_REDIRECT_URL`,
    /// `_SCOPES` (space or comma separated), `_OAUTH_URL`, `_API_URL`, `_ALLOWED_ORGS` (comma
    /// list of logins), `_MAP_ORGS` (bool), `_MEMBERSHIP_ORGS` (comma list), `_ROLES_CLAIM`, `_ROLE_OWNER`, `_ROLE_ADMIN`, `_ROLE_USER`,
    /// `_ROLE_REQUIRED`.
    ///
    /// # Errors
    /// [`OAuthError::Config`] naming the offending variable.
    pub fn from_env_prefixed(
        lookup: &impl Lookup,
        prefix: &str,
        public_origin: &Url,
    ) -> Result<Self, OAuthError> {
        let env = Env { lookup, prefix };
        let mut b = Self::builder(
            env.required("CLIENT_ID")?,
            env.secret("CLIENT_SECRET")?,
            env.redirect_url(public_origin)?,
        );
        if let Some(scopes) = env.list("SCOPES") {
            b.scopes = scopes;
        }
        b.oauth_url = env.url("OAUTH_URL")?;
        b.api_url = env.url("API_URL")?;
        if let Some(orgs) = env.list("ALLOWED_ORGS") {
            b.allowed_orgs = orgs;
        }
        if let Some(on) = env.bool("MAP_ORGS")? {
            b.map_memberships = on;
        }
        if let Some(orgs) = env.list("MEMBERSHIP_ORGS") {
            b.membership_orgs = orgs;
        }
        env.roles(&mut b.claims);
        b.finish()
    }

    fn endpoint(base: &Url, path: &str) -> Url {
        let mut url = base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .unwrap_or_else(|()| unreachable!("validated as a hierarchical URL"));
            segments.pop_if_empty();
            segments.extend(path.split('/'));
        }
        url
    }

    fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
}

/// Builder for [`GitHubConfig`]; `finish` validates.
#[derive(Clone, Debug)]
#[must_use = "call `.finish()` to build the config"]
pub struct GitHubConfigBuilder {
    client_id: String,
    client_secret: SecretString,
    redirect_url: Url,
    oauth_url: Option<Url>,
    api_url: Option<Url>,
    scopes: Vec<String>,
    claims: ClaimsConfig,
    allowed_orgs: Vec<String>,
    map_memberships: bool,
    membership_orgs: Vec<String>,
}

impl GitHubConfigBuilder {
    /// Base of the OAuth endpoints (GHES).
    pub fn oauth_url(mut self, url: Url) -> Self {
        self.oauth_url = Some(url);
        self
    }

    /// Base of the REST API (GHES).
    pub fn api_url(mut self, url: Url) -> Self {
        self.api_url = Some(url);
        self
    }

    /// Replace the requested scopes.
    pub fn scopes<I, S>(mut self, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.scopes = scopes.into_iter().map(Into::into).collect();
        self
    }

    /// Claim mapping.
    pub fn claims(mut self, claims: ClaimsConfig) -> Self {
        self.claims = claims;
        self
    }

    /// Gate login on membership of one of these organisations; adds the `read:org` scope.
    pub fn allowed_orgs<I, S>(mut self, orgs: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_orgs = orgs.into_iter().map(Into::into).collect();
        self
    }

    /// Map organisations and teams onto groups (see [`GitHubConfig::map_memberships`]).
    pub const fn map_memberships(mut self, on: bool) -> Self {
        self.map_memberships = on;
        self
    }

    /// Limit `map_memberships` to these organisations.
    pub fn membership_orgs<I, S>(mut self, orgs: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.membership_orgs = orgs.into_iter().map(Into::into).collect();
        self
    }

    /// Validate and build.
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the client id is empty, a URL is not `https` (loopback
    /// `http` excepted), or `membership_orgs` is set without `map_memberships`.
    pub fn finish(mut self) -> Result<GitHubConfig, OAuthError> {
        if self.client_id.trim().is_empty() {
            return Err(OAuthError::Config("client_id must not be empty".to_owned()));
        }
        let oauth_url = self
            .oauth_url
            .map_or_else(|| parse(DEFAULT_OAUTH_URL), Ok)?;
        let api_url = self.api_url.map_or_else(|| parse(DEFAULT_API_URL), Ok)?;
        require_https(&oauth_url, "oauth_url")?;
        require_https(&api_url, "api_url")?;
        require_https(&self.redirect_url, "redirect_url")?;
        if !self.allowed_orgs.is_empty() || self.map_memberships {
            ensure_scope(&mut self.scopes, "read:org");
        }
        if self.map_memberships {
            let groups = &mut self.claims.memberships.groups;
            if !groups.iter().any(|g| g == GITHUB_GROUPS_CLAIM) {
                groups.push(GITHUB_GROUPS_CLAIM.to_owned());
            }
        } else if !self.membership_orgs.is_empty() {
            return Err(OAuthError::Config(
                "membership_orgs needs map_memberships".to_owned(),
            ));
        }
        Ok(GitHubConfig {
            client_id: self.client_id,
            client_secret: self.client_secret,
            redirect_url: self.redirect_url,
            oauth_url,
            api_url,
            scopes: self.scopes,
            claims: self.claims,
            allowed_orgs: self.allowed_orgs,
            map_memberships: self.map_memberships,
            membership_orgs: self.membership_orgs,
        })
    }
}

fn parse(s: &str) -> Result<Url, OAuthError> {
    Url::parse(s).map_err(|e| OAuthError::Config(format!("{s}: {e}")))
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize)]
struct Email {
    #[serde(rename = "email")]
    address: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    verified: bool,
}

#[derive(Deserialize)]
struct Org {
    login: String,
}

#[derive(Deserialize)]
struct Team {
    slug: String,
    organization: Org,
}

/// GitHub as an [`IdentityProvider`]: `name() == "github"`, `issuer() == "https://github.com"`.
///
/// Refresh is never attempted (OAuth-app tokens do not expire; a session simply ends when the
/// GitHub token is revoked and the next profile call fails), and GitHub has no end-session
/// endpoint.
pub struct GitHub {
    cfg: GitHubConfig,
    http: OAuthClient,
    clock: std::sync::Arc<dyn mbr_testkit::Clock>,
    authorize: Url,
    token: Url,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub")
            .field("client_id", &self.cfg.client_id)
            .field("api_url", &self.cfg.api_url)
            .finish_non_exhaustive()
    }
}

impl GitHub {
    /// Build from `cfg` with the system clock.
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the HTTP client cannot be built.
    pub fn new(cfg: GitHubConfig) -> Result<Self, OAuthError> {
        Self::with_clock(cfg, std::sync::Arc::new(mbr_testkit::SystemClock))
    }

    /// Build from `cfg` with an explicit clock (token expiry).
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the HTTP client cannot be built.
    pub fn with_clock(
        cfg: GitHubConfig,
        clock: std::sync::Arc<dyn mbr_testkit::Clock>,
    ) -> Result<Self, OAuthError> {
        let http = OAuthClient::new(&[&cfg.oauth_url, &cfg.api_url])?;
        Ok(Self {
            authorize: GitHubConfig::endpoint(&cfg.oauth_url, "login/oauth/authorize"),
            token: GitHubConfig::endpoint(&cfg.oauth_url, "login/oauth/access_token"),
            cfg,
            http,
            clock,
        })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &GitHubConfig {
        &self.cfg
    }

    fn api(&self, path: &str) -> Url {
        GitHubConfig::endpoint(&self.cfg.api_url, path)
    }

    async fn profile(&self, path: &str, token: &SecretString) -> Result<Value, OAuthError> {
        self.profile_at(&self.api(path), token).await
    }

    async fn profile_at(&self, url: &Url, token: &SecretString) -> Result<Value, OAuthError> {
        self.http
            .get_json_bearer(url, token)
            .await
            .map_err(|e| match e {
                HttpError::Status { status: 401, .. } => {
                    OAuthError::Rejected("invalid_token".to_owned())
                }
                other => OAuthError::profile(other),
            })
    }

    async fn exchange_inner(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> Result<VerifiedIdentity, AuthError> {
        let redirect = self.cfg.redirect_url.to_string();
        let value = self
            .http
            .post_form_json(
                &self.token,
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", &self.cfg.client_id),
                    ("code", code),
                    ("redirect_uri", &redirect),
                    ("code_verifier", pending.pkce_verifier.expose()),
                ],
                Some((&self.cfg.client_id, &self.cfg.client_secret)),
            )
            .await
            .map_err(|e| match e {
                HttpError::Status { .. } if e.is_client_error() => {
                    OAuthError::Rejected(e.oauth_error().unwrap_or_else(|| "invalid_grant".into()))
                }
                other => OAuthError::exchange(other),
            })?;
        let tokens: TokenResponse =
            serde_json::from_value(value).map_err(|e| OAuthError::exchange(HttpError::Json(e)))?;
        // GitHub answers 200 with `{"error": ...}` for a bad or reused code.
        if let Some(error) = tokens.error {
            return Err(OAuthError::Rejected(error).into());
        }
        let access_token = tokens
            .access_token
            .map(SecretString::from)
            .ok_or_else(|| OAuthError::Rejected("missing_access_token".to_owned()))?;
        let granted = tokens.scope.as_deref().unwrap_or_default();
        let wants_email = granted.split(',').any(|s| s.trim() == "user:email")
            || self.cfg.has_scope("user:email");

        let Value::Object(mut claims) = self.profile("user", &access_token).await? else {
            return Err(OAuthError::Rejected("invalid_profile".to_owned()).into());
        };
        let sub = id_string(claims.get("id"))
            .ok_or_else(|| AuthError::InvalidToken("github profile has no id".to_owned()))?;
        claims.insert("sub".to_owned(), Value::String(sub));
        if !claims.get("name").is_some_and(Value::is_string)
            && let Some(login) = claims.get("login").cloned()
        {
            claims.insert("name".to_owned(), login);
        }
        if wants_email && !claims.get("email").is_some_and(Value::is_string) {
            self.fill_email(&mut claims, &access_token).await?;
        }
        let orgs = if self.cfg.allowed_orgs.is_empty() {
            None
        } else {
            Some(self.gate_orgs(&mut claims, &access_token).await?)
        };
        if self.cfg.map_memberships {
            self.map_groups(&mut claims, orgs, &access_token).await?;
        }
        let identity = map_identity(&claims, GITHUB_ISSUER, &self.cfg.claims)?;
        Ok(VerifiedIdentity {
            identity,
            id_token: None,
            access_token,
            refresh_token: tokens.refresh_token.map(SecretString::from),
            expires_at: tokens
                .expires_in
                .map(|secs| self.clock.now() + Duration::from_secs(secs)),
        })
    }

    /// `/user/emails`: the primary verified address, else any verified one. A 403/404 (scope not
    /// granted after all) leaves the claim as it is.
    async fn fill_email(
        &self,
        claims: &mut Claims,
        token: &SecretString,
    ) -> Result<(), OAuthError> {
        let value = match self.profile("user/emails", token).await {
            Ok(v) => v,
            Err(OAuthError::Profile(e))
                if e.downcast_ref::<HttpError>()
                    .and_then(HttpError::status)
                    .is_some_and(|s| s == 403 || s == 404) =>
            {
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let emails: Vec<Email> = serde_json::from_value(value).unwrap_or_default();
        let chosen = emails
            .iter()
            .find(|e| e.primary && e.verified)
            .or_else(|| emails.iter().find(|e| e.verified));
        if let Some(e) = chosen {
            claims.insert("email".to_owned(), Value::String(e.address.clone()));
        }
        Ok(())
    }

    async fn org_logins(&self, token: &SecretString) -> Result<Vec<String>, OAuthError> {
        let orgs: Vec<Org> = serde_json::from_value(self.profile("user/orgs", token).await?)
            .map_err(|e| OAuthError::profile(HttpError::Json(e)))?;
        Ok(orgs.into_iter().map(|o| o.login).collect())
    }

    /// `/user/orgs` into the `orgs` claim; [`OAuthError::NotAMember`] unless one is allowed.
    /// Returns the logins so membership mapping need not fetch them again.
    async fn gate_orgs(
        &self,
        claims: &mut Claims,
        token: &SecretString,
    ) -> Result<Vec<String>, OAuthError> {
        let logins = self.org_logins(token).await?;
        let allowed = logins.iter().any(|login| {
            self.cfg
                .allowed_orgs
                .iter()
                .any(|a| a.eq_ignore_ascii_case(login))
        });
        claims.insert(
            "orgs".to_owned(),
            Value::Array(logins.iter().cloned().map(Value::String).collect()),
        );
        if allowed {
            Ok(logins)
        } else {
            Err(OAuthError::NotAMember)
        }
    }

    /// `/user/orgs` (unless already fetched) and `/user/teams` into [`GITHUB_GROUPS_CLAIM`]:
    /// `/<org>` and `/<org>/<team-slug>`, limited to `membership_orgs` when set.
    async fn map_groups(
        &self,
        claims: &mut Claims,
        orgs: Option<Vec<String>>,
        token: &SecretString,
    ) -> Result<(), OAuthError> {
        let orgs = match orgs {
            Some(orgs) => orgs,
            None => self.org_logins(token).await?,
        };
        let mut url = self.api("user/teams");
        url.set_query(Some("per_page=100"));
        let teams: Vec<Team> = serde_json::from_value(self.profile_at(&url, token).await?)
            .map_err(|e| OAuthError::profile(HttpError::Json(e)))?;
        let keep = |org: &str| {
            self.cfg.membership_orgs.is_empty()
                || self
                    .cfg
                    .membership_orgs
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(org))
        };
        let groups = orgs
            .iter()
            .filter(|o| keep(o))
            .map(|o| format!("/{o}"))
            .chain(
                teams
                    .iter()
                    .filter(|t| keep(&t.organization.login))
                    .map(|t| format!("/{}/{}", t.organization.login, t.slug)),
            )
            .map(Value::String)
            .collect();
        claims.insert(GITHUB_GROUPS_CLAIM.to_owned(), Value::Array(groups));
        Ok(())
    }
}

impl IdentityProvider for GitHub {
    fn name(&self) -> &'static str {
        "github"
    }

    fn issuer(&self) -> &str {
        GITHUB_ISSUER
    }

    fn authorization_url(&self, pending: &PendingLogin) -> Url {
        let mut url = self.authorize.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.cfg.client_id)
            .append_pair("redirect_uri", self.cfg.redirect_url.as_str())
            .append_pair("scope", &self.cfg.scopes.join(" "))
            .append_pair("state", &pending.state)
            .append_pair("code_challenge", pending.pkce_verifier.challenge().as_str())
            .append_pair("code_challenge_method", pkce::METHOD);
        url
    }

    async fn exchange(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> Result<VerifiedIdentity, AuthError> {
        let span = tracing::info_span!(
            "auth.exchange",
            auth.provider = "github",
            auth.issuer = GITHUB_ISSUER,
        );
        self.exchange_inner(code, pending).instrument(span).await
    }

    fn refresh(
        &self,
        _token: &SecretString,
    ) -> impl Future<Output = Result<VerifiedIdentity, RefreshError>> + Send {
        std::future::ready(Err(RefreshError::Rejected))
    }

    fn end_session(
        &self,
        _verified: &VerifiedIdentity,
        _post_logout_redirect: &Url,
    ) -> Option<Url> {
        None
    }
}
