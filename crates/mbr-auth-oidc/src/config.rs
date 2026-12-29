//! `OidcConfig`: builder and `from_env`.

use std::path::PathBuf;
use std::time::Duration;

use mbr_auth_core::{ClaimsConfig, RoleMapping};
use mbr_config::{Lookup, Resolver};
use secrecy::SecretString;
use url::Url;

use crate::OidcError;

/// Default `scope`.
pub const DEFAULT_SCOPES: [&str; 3] = ["openid", "profile", "email"];

/// Scopes the `google` claims preset requests.
pub const GOOGLE_SCOPES: [&str; 3] = ["openid", "email", "profile"];
/// Default path appended to the public origin for the callback.
pub const DEFAULT_CALLBACK_PATH: &str = "/auth/callback";
/// Default clock leeway for ID-token times.
pub const DEFAULT_LEEWAY: Duration = Duration::from_secs(60);

/// Where the provider's endpoints come from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one value per process; the manual variant is the whole point of the enum"
)]
pub enum Endpoints {
    /// `GET <issuer>/.well-known/openid-configuration` once, at construction.
    Discover,
    /// Fixed endpoints for issuers without discovery.
    Manual {
        /// Authorization endpoint.
        authorization: Url,
        /// Token endpoint.
        token: Url,
        /// JWKS URI.
        jwks: Url,
        /// RP-initiated logout endpoint.
        end_session: Option<Url>,
        /// `UserInfo` endpoint.
        userinfo: Option<Url>,
    },
}

/// Everything the adapter needs; see `data-model.md` §3.
#[derive(Clone, Debug)]
pub struct OidcConfig {
    /// Issuer URL (`https` unless loopback).
    pub issuer: Url,
    /// `client_id`.
    pub client_id: String,
    /// `client_secret`; absent for public clients.
    pub client_secret: Option<SecretString>,
    /// Where the issuer sends the browser back.
    pub redirect_url: Url,
    /// Scopes requested at login.
    pub scopes: Vec<String>,
    /// Extra PEM root for the issuer's TLS certificate.
    pub ca_file: Option<PathBuf>,
    /// How claims map to an identity.
    pub claims: ClaimsConfig,
    /// Endpoint source.
    pub endpoints: Endpoints,
    /// Send `prompt=none` when the pending login's `return_to` carries `silent=1`.
    pub silent_reauth: bool,
    /// Refuse HTTP requests to any origin but the issuer's and [`Self::allowed_origins`].
    pub origin_locked: bool,
    /// Further origins the token, JWKS and `UserInfo` endpoints may be on, `http` ones included.
    pub allowed_origins: Vec<Url>,
    /// Clock leeway for `exp`/`iat`/`nbf`.
    pub leeway: Duration,
    /// Keep `email` only when the verified ID token says `email_verified: true` (Google).
    pub require_verified_email: bool,
    /// When non-empty, the verified `hd` (hosted domain) claim must equal one entry, compared
    /// case-insensitively; otherwise login fails with `not_a_member`. Stored lowercase.
    pub allowed_hosted_domains: Vec<String>,
}

impl OidcConfig {
    /// Start a builder.
    #[must_use]
    pub fn builder(issuer: Url, client_id: impl Into<String>) -> OidcConfigBuilder {
        OidcConfigBuilder {
            issuer,
            client_id: client_id.into(),
            client_secret: None,
            redirect_url: None,
            scopes: DEFAULT_SCOPES.iter().map(|s| (*s).to_owned()).collect(),
            ca_file: None,
            claims: ClaimsConfig::keycloak(),
            endpoints: Endpoints::Discover,
            silent_reauth: false,
            origin_locked: cfg!(feature = "origin-locked"),
            allowed_origins: Vec::new(),
            leeway: DEFAULT_LEEWAY,
            require_verified_email: false,
            allowed_hosted_domains: Vec::new(),
        }
    }

    /// Read `OIDC_*` from `lookup`; the redirect URL defaults to `<public_origin>/auth/callback`.
    ///
    /// # Errors
    /// [`OidcError::Config`] naming the offending variable.
    pub fn from_env(lookup: &impl Lookup, public_origin: &Url) -> Result<Self, OidcError> {
        Self::from_env_prefixed(lookup, "OIDC", public_origin)
    }

    /// As [`Self::from_env`] with another variable prefix (`<P>_ISSUER`, `<P>_CLIENT_ID`, …).
    ///
    /// Variables: `_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET` (`_FILE`/`_BASE64` too),
    /// `_REDIRECT_URL`, `_SCOPES` (space or comma separated), `_CA_FILE`, `_CLAIMS_PRESET`
    /// (`keycloak` | `generic` | `keycloak-client` | `google`), `_ALLOWED_DOMAINS` (`hd` allow-list),
    /// `_REQUIRE_VERIFIED_EMAIL` (default true for `google`), `_ROLES_CLAIM`, `_ROLE_OWNER`, `_ROLE_ADMIN`,
    /// `_ROLE_USER`, `_ROLE_REQUIRED`, `_MEMBERSHIP_CLIENTS` (comma lists), `_SILENT_REAUTH`, `_ORIGIN_LOCKED`,
    /// `_ALLOWED_ORIGINS` (comma list), `_LEEWAY_SECS`, and for issuers without discovery `_AUTHORIZATION_URL`, `_TOKEN_URL`,
    /// `_JWKS_URL`, `_END_SESSION_URL`, `_USERINFO_URL`.
    ///
    /// # Errors
    /// [`OidcError::Config`] naming the offending variable.
    pub fn from_env_prefixed(
        lookup: &impl Lookup,
        prefix: &str,
        public_origin: &Url,
    ) -> Result<Self, OidcError> {
        let env = Env { lookup, prefix };
        let issuer = env.url("ISSUER")?.ok_or_else(|| env.missing("ISSUER"))?;
        let client_id = env
            .string("CLIENT_ID")
            .ok_or_else(|| env.missing("CLIENT_ID"))?;
        let mut b = Self::builder(issuer, client_id);
        let resolver = Resolver::from_lookup(lookup);
        b.client_secret = resolver
            .secret_opt(&env.key("CLIENT_SECRET"))
            .map_err(|e| OidcError::Config(e.to_string()))?;
        b.redirect_url = Some(match env.url("REDIRECT_URL")? {
            Some(u) => u,
            None => public_origin
                .join(DEFAULT_CALLBACK_PATH)
                .map_err(|e| OidcError::Config(format!("PUBLIC_ORIGIN: {e}")))?,
        });
        let google = env.string("CLAIMS_PRESET").as_deref() == Some("google");
        if google {
            b.scopes = GOOGLE_SCOPES.iter().map(|s| (*s).to_owned()).collect();
            b.require_verified_email = true;
        }
        if let Some(v) = env.bool("REQUIRE_VERIFIED_EMAIL")? {
            b.require_verified_email = v;
        }
        if let Some(list) = env.string("ALLOWED_DOMAINS") {
            b.allowed_hosted_domains = list
                .split(',')
                .enumerate()
                .map(|(i, d)| {
                    let d = d.trim();
                    if d.is_empty() {
                        Err(env.invalid("ALLOWED_DOMAINS", &format!("entry {} is empty", i + 1)))
                    } else {
                        Ok(d.to_ascii_lowercase())
                    }
                })
                .collect::<Result<_, _>>()?;
        }
        if let Some(scopes) = env.string("SCOPES") {
            b.scopes = scopes
                .split([' ', ','])
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        b.ca_file = env.string("CA_FILE").map(PathBuf::from);
        b.claims = claims_from_env(&env, &b.client_id)?;
        if let Some(v) = env.bool("SILENT_REAUTH")? {
            b.silent_reauth = v;
        }
        if let Some(v) = env.bool("ORIGIN_LOCKED")? {
            b.origin_locked = v;
        }
        if let Some(list) = env.string("ALLOWED_ORIGINS") {
            b.allowed_origins = list
                .split(',')
                .enumerate()
                .map(|(i, raw)| {
                    let invalid = |reason: &str| {
                        env.invalid("ALLOWED_ORIGINS", &format!("entry {} {reason}", i + 1))
                    };
                    let url = Url::parse(raw.trim())
                        .map_err(|_| invalid("is not an origin like https://host:port"))?;
                    require_origin(&url).map_err(invalid)?;
                    Ok(url)
                })
                .collect::<Result<_, OidcError>>()?;
        }
        if let Some(secs) = env.string("LEEWAY_SECS") {
            let secs: u64 = secs
                .trim()
                .parse()
                .map_err(|_| env.invalid("LEEWAY_SECS", "expected whole seconds"))?;
            b.leeway = Duration::from_secs(secs);
        }
        if let Some(authorization) = env.url("AUTHORIZATION_URL")? {
            let token = env
                .url("TOKEN_URL")?
                .ok_or_else(|| env.missing("TOKEN_URL"))?;
            let jwks = env
                .url("JWKS_URL")?
                .ok_or_else(|| env.missing("JWKS_URL"))?;
            b.endpoints = Endpoints::Manual {
                authorization,
                token,
                jwks,
                end_session: env.url("END_SESSION_URL")?,
                userinfo: env.url("USERINFO_URL")?,
            };
        }
        b.finish()
    }

    /// The issuer as it appears in `iss`: no trailing slash.
    #[must_use]
    pub fn issuer_str(&self) -> &str {
        self.issuer.as_str().trim_end_matches('/')
    }
}

struct Env<'a, L> {
    lookup: &'a L,
    prefix: &'a str,
}

impl<L: Lookup> Env<'_, L> {
    fn key(&self, name: &str) -> String {
        format!("{}_{name}", self.prefix)
    }

    fn string(&self, name: &str) -> Option<String> {
        self.lookup
            .get(&self.key(name))
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    fn url(&self, name: &str) -> Result<Option<Url>, OidcError> {
        self.string(name)
            .map(|raw| Url::parse(&raw).map_err(|e| self.invalid(name, &format!("not a URL: {e}"))))
            .transpose()
    }

    fn bool(&self, name: &str) -> Result<Option<bool>, OidcError> {
        self.string(name)
            .map(|raw| match raw.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(self.invalid(name, "expected true or false")),
            })
            .transpose()
    }

    fn missing(&self, name: &str) -> OidcError {
        OidcError::Config(format!("{} is required", self.key(name)))
    }

    fn invalid(&self, name: &str, reason: &str) -> OidcError {
        OidcError::Config(format!("{}: {reason}", self.key(name)))
    }
}

/// Builder for [`OidcConfig`]; `finish` validates.
#[derive(Clone, Debug)]
pub struct OidcConfigBuilder {
    issuer: Url,
    client_id: String,
    client_secret: Option<SecretString>,
    redirect_url: Option<Url>,
    scopes: Vec<String>,
    ca_file: Option<PathBuf>,
    claims: ClaimsConfig,
    endpoints: Endpoints,
    silent_reauth: bool,
    origin_locked: bool,
    allowed_origins: Vec<Url>,
    leeway: Duration,
    require_verified_email: bool,
    allowed_hosted_domains: Vec<String>,
}

impl OidcConfigBuilder {
    /// Confidential client secret.
    #[must_use]
    pub fn client_secret(mut self, secret: SecretString) -> Self {
        self.client_secret = Some(secret);
        self
    }

    /// Callback URL (required).
    #[must_use]
    pub fn redirect_url(mut self, url: Url) -> Self {
        self.redirect_url = Some(url);
        self
    }

    /// Scopes (default `openid profile email`).
    #[must_use]
    pub fn scopes<I, S>(mut self, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.scopes = scopes.into_iter().map(Into::into).collect();
        self
    }

    /// Extra PEM root for the issuer's TLS certificate.
    #[must_use]
    pub fn ca_file(mut self, path: PathBuf) -> Self {
        self.ca_file = Some(path);
        self
    }

    /// Claims mapping (default [`ClaimsConfig::keycloak`]).
    #[must_use]
    pub fn claims(mut self, claims: ClaimsConfig) -> Self {
        self.claims = claims;
        self
    }

    /// Fixed endpoints for an issuer without discovery.
    #[must_use]
    pub fn manual_endpoints(
        mut self,
        authorization: Url,
        token: Url,
        jwks: Url,
        end_session: Option<Url>,
    ) -> Self {
        self.endpoints = Endpoints::Manual {
            authorization,
            token,
            jwks,
            end_session,
            userinfo: None,
        };
        self
    }

    /// Any [`Endpoints`] value.
    #[must_use]
    pub fn endpoints(mut self, endpoints: Endpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    /// Send `prompt=none` for `?silent=1` logins.
    #[must_use]
    pub const fn silent_reauth(mut self, on: bool) -> Self {
        self.silent_reauth = on;
        self
    }

    /// Lock HTTP requests to the issuer's origin and [`Self::allowed_origins`].
    #[must_use]
    pub const fn origin_locked(mut self, on: bool) -> Self {
        self.origin_locked = on;
        self
    }

    /// Further origins the token, JWKS and `UserInfo` endpoints may be on, such as the issuer's
    /// address inside a cluster. A listed `http` origin may be used without TLS, so the client
    /// secret and tokens cross that network in the clear.
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = Url>) -> Self {
        self.allowed_origins = origins.into_iter().collect();
        self
    }

    /// ID-token time leeway (capped by `mbr_auth_jwt::MAX_LEEWAY` at construction).
    #[must_use]
    pub const fn leeway(mut self, leeway: Duration) -> Self {
        self.leeway = leeway;
        self
    }

    /// Keep `email` only when `email_verified` is true in the verified token.
    #[must_use]
    pub const fn require_verified_email(mut self, on: bool) -> Self {
        self.require_verified_email = on;
        self
    }

    /// Restrict logins to these hosted domains (the verified `hd` claim). Empty allows any.
    #[must_use]
    pub fn allowed_hosted_domains<I, S>(mut self, domains: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.allowed_hosted_domains = domains
            .into_iter()
            .map(|d| d.as_ref().trim().to_ascii_lowercase())
            .collect();
        self
    }

    /// Validate and build.
    ///
    /// # Errors
    /// [`OidcError::Config`] when the issuer is not `https` (and not loopback), the redirect URL is
    /// missing, `client_id` or a scope is empty, `openid` is not among the scopes, or an allowed
    /// origin is more or less than one exact origin.
    pub fn finish(self) -> Result<OidcConfig, OidcError> {
        require_https(&self.issuer, "issuer")?;
        let redirect_url = self
            .redirect_url
            .ok_or_else(|| OidcError::Config("redirect_url is required".into()))?;
        if self.client_id.trim().is_empty() {
            return Err(OidcError::Config("client_id must not be empty".into()));
        }
        if self.allowed_hosted_domains.iter().any(String::is_empty) {
            return Err(OidcError::Config(
                "allowed hosted domains must not contain empty entries".into(),
            ));
        }
        if self.scopes.iter().any(|s| s.trim().is_empty()) {
            return Err(OidcError::Config(
                "scopes must not contain empty entries".into(),
            ));
        }
        if !self.scopes.iter().any(|s| s == "openid") {
            return Err(OidcError::Config("scopes must include `openid`".into()));
        }
        for origin in &self.allowed_origins {
            require_origin(origin)
                .map_err(|e| OidcError::Config(format!("allowed origins: an entry {e}")))?;
        }
        if let Endpoints::Manual {
            authorization,
            token,
            jwks,
            end_session,
            userinfo,
        } = &self.endpoints
        {
            // The browser goes to these two, so a listed origin doesn't excuse them from https.
            require_https(authorization, "authorization endpoint")?;
            if let Some(url) = end_session {
                require_https(url, "end_session endpoint")?;
            }
            for (url, what) in [
                (Some(token), "token endpoint"),
                (Some(jwks), "jwks uri"),
                (userinfo.as_ref(), "userinfo endpoint"),
            ] {
                if let Some(url) = url
                    && !self
                        .allowed_origins
                        .iter()
                        .any(|o| o.origin() == url.origin())
                {
                    require_https(url, what)?;
                }
            }
        }
        Ok(OidcConfig {
            issuer: self.issuer,
            client_id: self.client_id,
            client_secret: self.client_secret,
            redirect_url,
            scopes: self.scopes,
            ca_file: self.ca_file,
            claims: self.claims,
            endpoints: self.endpoints,
            silent_reauth: self.silent_reauth,
            origin_locked: self.origin_locked,
            allowed_origins: self.allowed_origins,
            leeway: self.leeway,
            require_verified_email: self.require_verified_email,
            allowed_hosted_domains: self.allowed_hosted_domains,
        })
    }
}

/// `_CLAIMS_PRESET`, `_ROLES_CLAIM`, `_ROLE_*` and `_MEMBERSHIP_CLIENTS`.
fn claims_from_env<L: Lookup>(
    env: &Env<'_, L>,
    client_id: &str,
) -> Result<ClaimsConfig, OidcError> {
    let mut claims = match env.string("CLAIMS_PRESET").as_deref() {
        None | Some("keycloak") => ClaimsConfig::keycloak(),
        Some("keycloak-client") => ClaimsConfig::keycloak_client(client_id),
        Some("generic" | "google") => ClaimsConfig::generic(),
        Some(_) => {
            return Err(env.invalid(
                "CLAIMS_PRESET",
                "unknown preset; expected keycloak, generic, keycloak-client or google",
            ));
        }
    };
    if let Some(claim) = env.string("ROLES_CLAIM") {
        claims.roles.claim = claim;
    }
    let RoleMapping {
        owner,
        admin,
        user,
        required,
        ..
    } = &mut claims.roles;
    for (key, slot) in [
        ("ROLE_OWNER", owner),
        ("ROLE_ADMIN", admin),
        ("ROLE_USER", user),
        ("ROLE_REQUIRED", required),
    ] {
        if let Some(list) = env.string(key) {
            *slot = list
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
    }
    if let Some(list) = env.string("MEMBERSHIP_CLIENTS") {
        claims.memberships.client_filter = list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
    }
    Ok(claims)
}

/// `localhost`, `127.0.0.0/8` or `::1`.
#[must_use]
pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// One exact `http(s)` origin. The error never quotes the entry, which may hold a password.
fn require_origin(url: &Url) -> Result<(), &'static str> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("must start with http:// or https://");
    }
    if url.host_str().is_none_or(|h| h.contains('*')) {
        return Err("must name one host, without wildcards");
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("must be only a scheme, host and port");
    }
    Ok(())
}

fn require_https(url: &Url, what: &str) -> Result<(), OidcError> {
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback(url) => Ok(()),
        scheme => Err(OidcError::Config(format!(
            "{what} must use https (got {scheme}://); plain http is allowed for loopback only"
        ))),
    }
}
