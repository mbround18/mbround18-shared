//! Discord `OAuth2` login: `/oauth2/authorize`, `/api/oauth2/token`, `/api/v10/users/@me` and the
//! guild endpoints for membership gating.

use std::time::Duration;

use mbr_auth_core::claims::map_identity;
use mbr_auth_core::{
    AuthError, Claims, ClaimsConfig, IdentityProvider, PendingLogin, RefreshError,
    VerifiedIdentity, pkce,
};
use mbr_config::Lookup;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use serde_json::Value;
use tracing::Instrument as _;
use url::Url;

use crate::env::{Env, ensure_scope, id_string, require_https};
use crate::{HttpError, OAuthClient, OAuthError};

/// The issuer every Discord identity carries, whatever base URL is configured.
pub const DISCORD_ISSUER: &str = "https://discord.com";
/// Default `scope`: the profile and its e-mail.
pub const DEFAULT_DISCORD_SCOPES: [&str; 2] = ["identify", "email"];
/// The claim the member's guild role ids land in when `guild_roles` is on.
pub const GUILD_ROLES_CLAIM: &str = "guild_roles";
const DEFAULT_BASE_URL: &str = "https://discord.com";
/// The claim `map_guilds` writes the `/<guild_id>` groups into.
pub const DISCORD_GROUPS_CLAIM: &str = "discord_guilds";
/// The claim `map_guilds` writes `{<guild_id>: {roles: [..]}}` into, read as resource-scoped
/// roles.
pub const DISCORD_GUILD_ROLES_CLAIM: &str = "discord_guild_roles";

/// Discord adapter settings. Build with [`DiscordConfig::builder`] or [`DiscordConfig::from_env`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DiscordConfig {
    /// Application client id.
    pub client_id: String,
    /// Application client secret.
    pub client_secret: SecretString,
    /// Where Discord sends the browser back; must be one of the application's redirects.
    pub redirect_url: Url,
    /// Base URL (`https://discord.com`); authorize, token and API paths hang off it.
    pub base_url: Url,
    /// Requested scopes.
    pub scopes: Vec<String>,
    /// When set, only members of this guild (snowflake id) may log in; adds the `guilds` scope.
    pub required_guild: Option<String>,
    /// With `required_guild`, fetch the member's role ids into the [`GUILD_ROLES_CLAIM`] claim;
    /// adds the `guilds.members.read` scope. Point `claims.roles.claim` at it to map them.
    pub guild_roles: bool,
    /// Map membership of these guilds (snowflake ids) onto group `/<guild_id>` and roles scoped
    /// to the guild; adds the `guilds` and `guilds.members.read` scopes and makes one member
    /// call per guild. Empty by default: no extra scope and no extra calls.
    pub map_guilds: Vec<String>,
    /// Claim-to-identity mapping over the `/users/@me` object. Default [`ClaimsConfig::generic`].
    pub claims: ClaimsConfig,
}

impl DiscordConfig {
    /// Start building.
    pub fn builder(
        client_id: impl Into<String>,
        client_secret: SecretString,
        redirect_url: Url,
    ) -> DiscordConfigBuilder {
        DiscordConfigBuilder {
            client_id: client_id.into(),
            client_secret,
            redirect_url,
            base_url: None,
            scopes: DEFAULT_DISCORD_SCOPES.map(str::to_owned).to_vec(),
            required_guild: None,
            guild_roles: false,
            map_guilds: Vec::new(),
            claims: ClaimsConfig::generic(),
        }
    }

    /// Read `DISCORD_*` from `lookup`; the redirect URL defaults to `<public_origin>/auth/callback`.
    ///
    /// # Errors
    /// [`OAuthError::Config`] naming the offending variable.
    pub fn from_env(lookup: &impl Lookup, public_origin: &Url) -> Result<Self, OAuthError> {
        Self::from_env_prefixed(lookup, "DISCORD", public_origin)
    }

    /// As [`Self::from_env`] with another variable prefix.
    ///
    /// Variables: `_CLIENT_ID`, `_CLIENT_SECRET` (`_FILE`/`_BASE64` too), `_REDIRECT_URL`,
    /// `_SCOPES`, `_BASE_URL`, `_REQUIRED_GUILD`, `_GUILD_ROLES` (bool), `_MAP_GUILDS` (comma
    /// list of guild ids), `_ROLES_CLAIM`, `_ROLE_OWNER`, `_ROLE_ADMIN`, `_ROLE_USER`,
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
        b.base_url = env.url("BASE_URL")?;
        b.required_guild = env.string("REQUIRED_GUILD");
        if let Some(v) = env.bool("GUILD_ROLES")? {
            b.guild_roles = v;
        }
        if let Some(guilds) = env.list("MAP_GUILDS") {
            b.map_guilds = guilds;
        }
        env.roles(&mut b.claims);
        b.finish()
    }

    fn endpoint(&self, path: &str) -> Url {
        let mut url = self.base_url.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .unwrap_or_else(|()| unreachable!("validated as a hierarchical URL"));
            segments.pop_if_empty();
            segments.extend(path.split('/'));
        }
        url
    }
}

/// Builder for [`DiscordConfig`]; `finish` validates.
#[derive(Clone, Debug)]
#[must_use = "call `.finish()` to build the config"]
pub struct DiscordConfigBuilder {
    client_id: String,
    client_secret: SecretString,
    redirect_url: Url,
    base_url: Option<Url>,
    scopes: Vec<String>,
    required_guild: Option<String>,
    guild_roles: bool,
    map_guilds: Vec<String>,
    claims: ClaimsConfig,
}

impl DiscordConfigBuilder {
    /// Base URL (tests point this at a mock).
    pub fn base_url(mut self, url: Url) -> Self {
        self.base_url = Some(url);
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

    /// Gate login on membership of this guild.
    pub fn required_guild(mut self, guild_id: impl Into<String>) -> Self {
        self.required_guild = Some(guild_id.into());
        self
    }

    /// Fetch the member's role ids in the required guild.
    pub const fn guild_roles(mut self, on: bool) -> Self {
        self.guild_roles = on;
        self
    }

    /// Map membership of these guilds onto groups and roles (see [`DiscordConfig::map_guilds`]).
    pub fn map_guilds<I, S>(mut self, guilds: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.map_guilds = guilds.into_iter().map(Into::into).collect();
        self
    }

    /// Claim mapping.
    pub fn claims(mut self, claims: ClaimsConfig) -> Self {
        self.claims = claims;
        self
    }

    /// Validate and build.
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the client id is empty, a URL is not `https` (loopback `http`
    /// excepted), `guild_roles` is on without `required_guild`, or `map_guilds` is set while the
    /// claim mapping already reads client roles from another claim.
    pub fn finish(mut self) -> Result<DiscordConfig, OAuthError> {
        if self.client_id.trim().is_empty() {
            return Err(OAuthError::Config("client_id must not be empty".to_owned()));
        }
        let base_url = match self.base_url {
            Some(u) => u,
            None => Url::parse(DEFAULT_BASE_URL)
                .map_err(|e| OAuthError::Config(format!("{DEFAULT_BASE_URL}: {e}")))?,
        };
        require_https(&base_url, "base_url")?;
        require_https(&self.redirect_url, "redirect_url")?;
        if self.required_guild.is_some() {
            ensure_scope(&mut self.scopes, "guilds");
            if self.guild_roles {
                ensure_scope(&mut self.scopes, "guilds.members.read");
            }
        } else if self.guild_roles {
            return Err(OAuthError::Config(
                "guild_roles needs required_guild".to_owned(),
            ));
        }
        if !self.map_guilds.is_empty() {
            ensure_scope(&mut self.scopes, "guilds");
            ensure_scope(&mut self.scopes, "guilds.members.read");
            let m = &mut self.claims.memberships;
            match m.client_roles.as_deref() {
                None => m.client_roles = Some(DISCORD_GUILD_ROLES_CLAIM.to_owned()),
                Some(DISCORD_GUILD_ROLES_CLAIM) => {}
                Some(other) => {
                    return Err(OAuthError::Config(format!(
                        "map_guilds needs claims.memberships.client_roles unset, not {other:?}"
                    )));
                }
            }
            if !m.groups.iter().any(|g| g == DISCORD_GROUPS_CLAIM) {
                m.groups.push(DISCORD_GROUPS_CLAIM.to_owned());
            }
        }
        Ok(DiscordConfig {
            client_id: self.client_id,
            client_secret: self.client_secret,
            redirect_url: self.redirect_url,
            base_url,
            scopes: self.scopes,
            required_guild: self.required_guild,
            guild_roles: self.guild_roles,
            map_guilds: self.map_guilds,
            claims: self.claims,
        })
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct Guild {
    id: String,
}

#[derive(Deserialize)]
struct Member {
    #[serde(default)]
    roles: Vec<String>,
}

/// Discord as an [`IdentityProvider`]: `name() == "discord"`, `issuer() == "https://discord.com"`.
///
/// Refresh uses the `refresh_token` grant and re-reads the profile (and guild membership);
/// Discord has no end-session endpoint.
pub struct Discord {
    cfg: DiscordConfig,
    http: OAuthClient,
    clock: std::sync::Arc<dyn mbr_testkit::Clock>,
    authorize: Url,
    token: Url,
}

impl std::fmt::Debug for Discord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Discord")
            .field("client_id", &self.cfg.client_id)
            .field("required_guild", &self.cfg.required_guild)
            .finish_non_exhaustive()
    }
}

impl Discord {
    /// Build from `cfg` with the system clock.
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the HTTP client cannot be built.
    pub fn new(cfg: DiscordConfig) -> Result<Self, OAuthError> {
        Self::with_clock(cfg, std::sync::Arc::new(mbr_testkit::SystemClock))
    }

    /// Build from `cfg` with an explicit clock (token expiry).
    ///
    /// # Errors
    /// [`OAuthError::Config`] when the HTTP client cannot be built.
    pub fn with_clock(
        cfg: DiscordConfig,
        clock: std::sync::Arc<dyn mbr_testkit::Clock>,
    ) -> Result<Self, OAuthError> {
        let http = OAuthClient::new(&[&cfg.base_url])?;
        Ok(Self {
            authorize: cfg.endpoint("oauth2/authorize"),
            token: cfg.endpoint("api/oauth2/token"),
            cfg,
            http,
            clock,
        })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &DiscordConfig {
        &self.cfg
    }

    async fn token_request(&self, params: &[(&str, &str)]) -> Result<TokenResponse, OAuthError> {
        let value = self
            .http
            .post_form_json(
                &self.token,
                params,
                Some((&self.cfg.client_id, &self.cfg.client_secret)),
            )
            .await
            .map_err(|e| match e {
                HttpError::Status { .. } if e.is_client_error() => {
                    OAuthError::Rejected(e.oauth_error().unwrap_or_else(|| "invalid_grant".into()))
                }
                other => OAuthError::exchange(other),
            })?;
        serde_json::from_value(value).map_err(|e| OAuthError::exchange(HttpError::Json(e)))
    }

    async fn api(&self, path: &str, token: &SecretString) -> Result<Value, OAuthError> {
        self.http
            .get_json_bearer(&self.cfg.endpoint(&format!("api/v10/{path}")), token)
            .await
            .map_err(|e| match e {
                HttpError::Status { status: 401, .. } => {
                    OAuthError::Rejected("invalid_token".to_owned())
                }
                other => OAuthError::profile(other),
            })
    }

    /// `/users/@me` (+ guild gating) into claims the mapping understands.
    async fn claims(&self, token: &SecretString) -> Result<Claims, OAuthError> {
        let Value::Object(mut claims) = self.api("users/@me", token).await? else {
            return Err(OAuthError::Rejected("invalid_profile".to_owned()));
        };
        let sub = id_string(claims.get("id"))
            .ok_or_else(|| OAuthError::Rejected("discord profile has no id".to_owned()))?;
        claims.insert("sub".to_owned(), Value::String(sub));
        let name = claims
            .get("global_name")
            .filter(|v| v.is_string())
            .or_else(|| claims.get("username"))
            .cloned();
        if let Some(name) = name {
            claims.insert("name".to_owned(), name);
        }
        if claims.get("verified") != Some(&Value::Bool(true)) {
            claims.remove("email");
        }
        if let Some(guild) = &self.cfg.required_guild {
            let guilds: Vec<Guild> =
                serde_json::from_value(self.api("users/@me/guilds", token).await?)
                    .map_err(|e| OAuthError::profile(HttpError::Json(e)))?;
            let ids: Vec<String> = guilds.into_iter().map(|g| g.id).collect();
            let member = ids.iter().any(|id| id == guild);
            claims.insert(
                "guilds".to_owned(),
                Value::Array(ids.into_iter().map(Value::String).collect()),
            );
            if !member {
                return Err(OAuthError::NotAMember);
            }
            if self.cfg.guild_roles {
                let member: Member = serde_json::from_value(
                    self.api(&format!("users/@me/guilds/{guild}/member"), token)
                        .await?,
                )
                .map_err(|e| OAuthError::profile(HttpError::Json(e)))?;
                claims.insert(
                    GUILD_ROLES_CLAIM.to_owned(),
                    Value::Array(member.roles.into_iter().map(Value::String).collect()),
                );
            }
        }
        if !self.cfg.map_guilds.is_empty() {
            self.map_guilds(&mut claims, token).await?;
        }
        Ok(claims)
    }

    /// One `/users/@me/guilds/{id}/member` per `map_guilds` entry: a 404 means not a member;
    /// a member gets group `/<id>` and an entry in [`DISCORD_GUILD_ROLES_CLAIM`].
    async fn map_guilds(
        &self,
        claims: &mut Claims,
        token: &SecretString,
    ) -> Result<(), OAuthError> {
        let mut groups = Vec::new();
        let mut roles = serde_json::Map::new();
        for guild in &self.cfg.map_guilds {
            let value = match self
                .api(&format!("users/@me/guilds/{guild}/member"), token)
                .await
            {
                Ok(v) => v,
                Err(OAuthError::Profile(e))
                    if e.downcast_ref::<HttpError>()
                        .and_then(HttpError::status)
                        .is_some_and(|s| s == 404) =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            };
            let member: Member = serde_json::from_value(value)
                .map_err(|e| OAuthError::profile(HttpError::Json(e)))?;
            groups.push(Value::String(format!("/{guild}")));
            roles.insert(guild.clone(), serde_json::json!({ "roles": member.roles }));
        }
        claims.insert(DISCORD_GROUPS_CLAIM.to_owned(), Value::Array(groups));
        claims.insert(DISCORD_GUILD_ROLES_CLAIM.to_owned(), Value::Object(roles));
        Ok(())
    }

    fn verified(
        &self,
        claims: &Claims,
        tokens: TokenResponse,
    ) -> Result<VerifiedIdentity, AuthError> {
        let identity = map_identity(claims, DISCORD_ISSUER, &self.cfg.claims)?;
        Ok(VerifiedIdentity {
            identity,
            id_token: None,
            access_token: SecretString::from(tokens.access_token),
            refresh_token: tokens.refresh_token.map(SecretString::from),
            expires_at: tokens
                .expires_in
                .map(|secs| self.clock.now() + Duration::from_secs(secs)),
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
                ("client_id", &self.cfg.client_id),
                ("code", code),
                ("redirect_uri", &redirect),
                ("code_verifier", pending.pkce_verifier.expose()),
            ])
            .await?;
        let access = SecretString::from(tokens.access_token.clone());
        let claims = self.claims(&access).await?;
        self.verified(&claims, tokens)
    }

    async fn refresh_inner(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError> {
        let tokens = self
            .token_request(&[
                ("grant_type", "refresh_token"),
                ("client_id", &self.cfg.client_id),
                ("refresh_token", token.expose_secret()),
            ])
            .await
            .map_err(refresh_error)?;
        let access = SecretString::from(tokens.access_token.clone());
        let claims = self.claims(&access).await.map_err(refresh_error)?;
        self.verified(&claims, tokens)
            .map_err(|_| RefreshError::Rejected)
    }
}

fn refresh_error(e: OAuthError) -> RefreshError {
    match e {
        OAuthError::Exchange(src) | OAuthError::Profile(src) => RefreshError::Transient(src),
        _ => RefreshError::Rejected,
    }
}

impl IdentityProvider for Discord {
    fn name(&self) -> &'static str {
        "discord"
    }

    fn issuer(&self) -> &str {
        DISCORD_ISSUER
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
            auth.provider = "discord",
            auth.issuer = DISCORD_ISSUER,
        );
        self.exchange_inner(code, pending).instrument(span).await
    }

    async fn refresh(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError> {
        let span = tracing::info_span!(
            "auth.refresh",
            auth.provider = "discord",
            auth.issuer = DISCORD_ISSUER,
        );
        self.refresh_inner(token).instrument(span).await
    }

    fn end_session(
        &self,
        _verified: &VerifiedIdentity,
        _post_logout_redirect: &Url,
    ) -> Option<Url> {
        None
    }
}
