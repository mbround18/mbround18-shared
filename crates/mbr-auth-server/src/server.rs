//! [`AuthorizationServer`]: the HTTP-free core. Every flow is a method; the `axum` feature puts
//! routes in front of them.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_auth_core::pkce::Verifier;
use mbr_auth_core::token::random_token;
use mbr_auth_core::{TokenHash, ct_eq};
use mbr_testkit::{Clock, OsRandom, RandomSource, SystemClock};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::Instrument as _;
use url::Url;

use crate::consent::{Consent, ConsentRequest, Decision, ScopeLine};
use crate::error::{AuthzError, Result};
use crate::metrics;
use crate::model::{
    AuthorizationRequest, Client, ClientKind, Code, EndReason, Grant, GrantIdentity, GrantSummary,
    TokenKind, TokenRecord, check_challenge, check_client_name, check_extra, check_state,
    check_subject, limits,
};
use crate::redirect;
use crate::scopes::{Scope, ScopeCatalog, ScopeSet};
use crate::store::{CodeTake, DynStore, GrantStore, Rotation, SweepPolicy, SweepReport};

const ACCESS_PREFIX: &str = "mat_";
const REFRESH_PREFIX: &str = "mrt_";
const CODE_PREFIX: &str = "mac_";
const CACHE_TTL: Duration = Duration::from_secs(2);
const CACHE_MAX: usize = 10_000;
const TOUCH_EVERY: Duration = Duration::from_secs(3600);

/// Which ways a client may register (research R7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Registration {
    /// RFC 7591 dynamic registration only.
    Dynamic,
    /// Client ID metadata documents only (feature `client-metadata`).
    MetadataDocuments,
    /// Both (the default; documents need feature `client-metadata`).
    #[default]
    Both,
    /// Neither: clients must be added with [`AuthorizationServer::add_client`].
    None,
}

impl Registration {
    const fn dynamic(self) -> bool {
        matches!(self, Self::Dynamic | Self::Both)
    }

    const fn documents(self) -> bool {
        cfg!(feature = "client-metadata") && matches!(self, Self::MetadataDocuments | Self::Both)
    }
}

/// An RFC 7591 registration request (public clients only).
#[derive(Debug, Clone, Default, Deserialize)]
#[non_exhaustive]
pub struct ClientRegistration {
    /// Required: 1–10 addresses.
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    /// Shown on the consent page.
    pub client_name: Option<String>,
    /// Must be `none` when sent.
    pub token_endpoint_auth_method: Option<String>,
    /// A subset of `authorization_code` and `refresh_token`.
    pub grant_types: Option<Vec<String>>,
    /// A subset of `code`.
    pub response_types: Option<Vec<String>>,
}

impl ClientRegistration {
    /// A request for these redirect addresses.
    #[must_use]
    pub fn new(redirect_uris: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            redirect_uris: redirect_uris.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Set the name.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.client_name = Some(name.into());
        self
    }
}

/// The parameters of an authorization request, as sent.
#[derive(Debug, Clone, Default, Deserialize)]
#[non_exhaustive]
pub struct AuthorizeParams {
    /// Must be `code`.
    pub response_type: Option<String>,
    /// The client.
    pub client_id: Option<String>,
    /// The redirect address; optional when the client registered exactly one.
    pub redirect_uri: Option<String>,
    /// Space-separated scopes; the defaults when absent.
    pub scope: Option<String>,
    /// Returned unchanged.
    pub state: Option<String>,
    /// The S256 challenge.
    pub code_challenge: Option<String>,
    /// Must be `S256`.
    pub code_challenge_method: Option<String>,
    /// The resource (RFC 8707); optional when only one is configured.
    pub resource: Option<String>,
}

/// What to do with the person's browser after [`AuthorizationServer::authorize`].
#[derive(Debug)]
pub enum AuthorizeOutcome {
    /// Send them to the consent page.
    Consent(Url),
    /// Send them back to the client with an error.
    RedirectError(Url),
    /// The redirect address can't be trusted: show this error (or the service's error page).
    ShowError {
        /// The error.
        error: AuthzError,
        /// The service's error page, when [`Consent::error_page`] gives one.
        page: Option<Url>,
    },
}

/// A token request with `grant_type=authorization_code`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CodeExchange {
    /// The code.
    pub code: SecretString,
    /// The client.
    pub client_id: String,
    /// The redirect address sent with the authorization request.
    pub redirect_uri: String,
    /// The PKCE verifier.
    pub code_verifier: SecretString,
    /// The resource, when sent; must equal the grant's.
    pub resource: Option<String>,
}

impl CodeExchange {
    /// A code exchange.
    #[must_use]
    pub fn new(
        code: SecretString,
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
        code_verifier: SecretString,
    ) -> Self {
        Self {
            code,
            client_id: client_id.into(),
            redirect_uri: redirect_uri.into(),
            code_verifier,
            resource: None,
        }
    }

    /// Name the resource.
    #[must_use]
    pub fn resource(mut self, resource: impl Into<String>) -> Self {
        self.resource = Some(resource.into());
        self
    }
}

/// A token request with `grant_type=refresh_token`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RefreshRequest {
    /// The current refresh token.
    pub refresh_token: SecretString,
    /// The client.
    pub client_id: String,
    /// A narrower scope set, when sent.
    pub scope: Option<String>,
    /// The resource, when sent; must equal the grant's.
    pub resource: Option<String>,
}

impl RefreshRequest {
    /// A refresh.
    #[must_use]
    pub fn new(refresh_token: SecretString, client_id: impl Into<String>) -> Self {
        Self {
            refresh_token,
            client_id: client_id.into(),
            scope: None,
            resource: None,
        }
    }

    /// Ask for fewer scopes.
    #[must_use]
    pub fn scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = Some(scope.into());
        self
    }
}

/// A successful token response. `Debug` shows no token.
#[derive(Clone)]
pub struct TokenResponse {
    /// `mat_…`.
    pub access_token: SecretString,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    /// `mrt_…`; the previous one stops working.
    pub refresh_token: SecretString,
    /// The scopes of the access token.
    pub scope: ScopeSet,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("access_token", &"[redacted]")
            .field("expires_in", &self.expires_in)
            .field("refresh_token", &"[redacted]")
            .field("scope", &self.scope.to_string())
            .finish()
    }
}

impl TokenResponse {
    /// The RFC 6749 JSON body.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "access_token": self.access_token.expose_secret(),
            "token_type": "Bearer",
            "expires_in": self.expires_in,
            "refresh_token": self.refresh_token.expose_secret(),
            "scope": self.scope.to_string(),
        })
    }
}

/// Builds an [`AuthorizationServer`].
#[must_use = "call finish() to build the server"]
pub struct AuthorizationServerBuilder {
    issuer: Url,
    resources: Vec<Url>,
    scopes: Vec<Scope>,
    registration: Registration,
    consent: Option<Arc<dyn Consent>>,
    store: Option<Arc<dyn DynStore>>,
    clock: Arc<dyn Clock>,
    random: Arc<dyn RandomSource>,
    request_ttl: Duration,
    code_ttl: Duration,
    access_ttl: Duration,
    idle_limit: Duration,
    max_lifetime: Option<Duration>,
    unused_client_after: Duration,
    keep_ended: Duration,
    base_path: String,
    errors: Vec<String>,
    #[cfg(feature = "client-metadata")]
    allow_private_metadata: bool,
}

impl fmt::Debug for AuthorizationServerBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationServerBuilder")
            .field("issuer", &self.issuer.as_str())
            .finish_non_exhaustive()
    }
}

impl AuthorizationServerBuilder {
    /// Another resource tokens may be issued for.
    pub fn resource(mut self, resource: Url) -> Self {
        self.resources.push(resource);
        self
    }

    /// Declare a scope with its plain-words text.
    pub fn scope(mut self, id: impl Into<String>, description: impl Into<String>) -> Self {
        self.scopes.push(Scope {
            id: id.into(),
            description: description.into(),
            default: false,
            includes: BTreeSet::new(),
        });
        self
    }

    /// Declare a scope that is granted when a request names none.
    pub fn default_scope(mut self, id: impl Into<String>, description: impl Into<String>) -> Self {
        self = self.scope(id, description);
        if let Some(last) = self.scopes.last_mut() {
            last.default = true;
        }
        self
    }

    /// The last declared scope also grants these (research R16).
    pub fn includes<I: IntoIterator<Item = S>, S: Into<String>>(mut self, ids: I) -> Self {
        match self.scopes.last_mut() {
            Some(last) => last.includes.extend(ids.into_iter().map(Into::into)),
            None => self
                .errors
                .push("includes() must follow scope()".to_owned()),
        }
        self
    }

    /// Which ways clients may register.
    pub const fn registration(mut self, registration: Registration) -> Self {
        self.registration = registration;
        self
    }

    /// Where people decide. Required.
    pub fn consent(mut self, consent: impl Consent) -> Self {
        self.consent = Some(Arc::new(consent));
        self
    }

    /// Where state lives. Required.
    pub fn store(mut self, store: impl GrantStore) -> Self {
        self.store = Some(Arc::new(store));
        self
    }

    /// The clock (default: the system clock).
    pub fn clock(mut self, clock: impl Clock + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// The random source (default: the OS).
    pub fn random(mut self, random: impl RandomSource + 'static) -> Self {
        self.random = Arc::new(random);
        self
    }

    /// How long a pending request lasts (default 10 min).
    pub const fn request_ttl(mut self, ttl: Duration) -> Self {
        self.request_ttl = ttl;
        self
    }

    /// How long a code lasts (default 60 s).
    pub const fn code_ttl(mut self, ttl: Duration) -> Self {
        self.code_ttl = ttl;
        self
    }

    /// How long an access token lasts (default 1 h).
    pub const fn access_ttl(mut self, ttl: Duration) -> Self {
        self.access_ttl = ttl;
        self
    }

    /// End grants unused for this long (default 90 days).
    pub const fn idle_limit(mut self, limit: Duration) -> Self {
        self.idle_limit = limit;
        self
    }

    /// End grants older than this (default: never).
    pub const fn max_lifetime(mut self, max: Option<Duration>) -> Self {
        self.max_lifetime = max;
        self
    }

    /// Delete dynamic clients that never got a grant after this long (default 24 h).
    pub const fn unused_client_after(mut self, after: Duration) -> Self {
        self.unused_client_after = after;
        self
    }

    /// Where the OAuth endpoints live, from the origin (default `/oauth`).
    pub fn base_path(mut self, path: impl Into<String>) -> Self {
        self.base_path = path.into();
        self
    }

    /// Test hook: fetch client metadata documents from `http` and private addresses (a local
    /// mock server). Never use in production: it removes the SSRF guard.
    #[cfg(feature = "client-metadata")]
    #[doc(hidden)]
    pub const fn allow_private_client_metadata(mut self) -> Self {
        self.allow_private_metadata = true;
        self
    }

    /// Check everything and build.
    ///
    /// # Errors
    /// [`AuthzError::Config`] naming the problem.
    pub fn finish(self) -> Result<AuthorizationServer> {
        if let Some(e) = self.errors.into_iter().next() {
            return Err(AuthzError::Config(e));
        }
        check_https(&self.issuer, "issuer")?;
        if self.issuer.query().is_some() || self.issuer.fragment().is_some() {
            return Err(AuthzError::Config(
                "the issuer may not have a query or fragment".into(),
            ));
        }
        let mut resources = Vec::new();
        for r in self.resources {
            let r = canonical_resource(r)?;
            if !resources.contains(&r) {
                resources.push(r);
            }
        }
        let catalog = ScopeCatalog::new(self.scopes)?;
        if catalog.iter().next().is_none() {
            return Err(AuthzError::Config("declare at least one scope".into()));
        }
        let consent = self.consent.ok_or_else(|| {
            AuthzError::Config("a consent page is required: call consent()".into())
        })?;
        let store = self
            .store
            .ok_or_else(|| AuthzError::Config("a store is required: call store()".into()))?;
        let base = self.base_path.trim_end_matches('/').to_owned();
        if !base.starts_with('/') || base.len() < 2 {
            return Err(AuthzError::Config(
                "base_path must start with / and not be /".into(),
            ));
        }
        Ok(AuthorizationServer {
            inner: Arc::new(Inner {
                issuer: self.issuer,
                resources: RwLock::new(resources),
                catalog: Arc::new(catalog),
                registration: self.registration,
                consent,
                store,
                clock: self.clock,
                random: self.random,
                request_ttl: self.request_ttl,
                code_ttl: self.code_ttl,
                access_ttl: self.access_ttl,
                idle_limit: self.idle_limit,
                max_lifetime: self.max_lifetime,
                unused_client_after: self.unused_client_after,
                keep_ended: self.keep_ended,
                base_path: base,
                cache: Mutex::new(HashMap::new()),
                #[cfg(feature = "client-metadata")]
                fetcher: if self.allow_private_metadata {
                    crate::client_metadata::Fetcher::allowing_private()
                } else {
                    crate::client_metadata::Fetcher::new()
                },
            }),
        })
    }
}

/// `https`, or `http` to this machine.
pub(crate) fn check_https(url: &Url, what: &str) -> Result<()> {
    match url.scheme() {
        "https" => Ok(()),
        "http" if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) => Ok(()),
        _ => Err(AuthzError::Config(format!(
            "the {what} must be https (http only on localhost): {url}"
        ))),
    }
}

/// Lower-case scheme and host (the URL parser does both), no fragment, https or loopback.
pub(crate) fn canonical_resource(url: Url) -> Result<Url> {
    check_https(&url, "resource")?;
    if url.fragment().is_some() {
        return Err(AuthzError::Config(format!(
            "resource {url} may not have a fragment"
        )));
    }
    Ok(url)
}

struct CacheEntry {
    identity: GrantIdentity,
    at: Instant,
    expires_at: SystemTime,
}

struct Inner {
    issuer: Url,
    resources: RwLock<Vec<Url>>,
    catalog: Arc<ScopeCatalog>,
    registration: Registration,
    consent: Arc<dyn Consent>,
    store: Arc<dyn DynStore>,
    clock: Arc<dyn Clock>,
    random: Arc<dyn RandomSource>,
    request_ttl: Duration,
    code_ttl: Duration,
    access_ttl: Duration,
    idle_limit: Duration,
    max_lifetime: Option<Duration>,
    unused_client_after: Duration,
    keep_ended: Duration,
    base_path: String,
    cache: Mutex<HashMap<String, CacheEntry>>,
    #[cfg(feature = "client-metadata")]
    fetcher: crate::client_metadata::Fetcher,
}

/// An OAuth authorisation server for MCP services. Cheap to clone.
#[derive(Clone)]
pub struct AuthorizationServer {
    inner: Arc<Inner>,
}

impl fmt::Debug for AuthorizationServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationServer")
            .field("issuer", &self.inner.issuer.as_str())
            .finish_non_exhaustive()
    }
}

fn random_id(random: &dyn RandomSource, bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    random.fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

fn prefixed(random: &dyn RandomSource, prefix: &str) -> SecretString {
    let token = random_token(random);
    SecretString::from(format!("{prefix}{}", token.expose_secret()))
}

const fn secs(d: Duration) -> u64 {
    d.as_secs()
}

fn valid_verifier(v: &str) -> bool {
    (43..=128).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

impl AuthorizationServer {
    /// Start building: tokens are issued by `issuer` for `resource` (more with `.resource()`).
    pub fn builder(issuer: Url, resource: Url) -> AuthorizationServerBuilder {
        AuthorizationServerBuilder {
            issuer,
            resources: vec![resource],
            scopes: Vec::new(),
            registration: Registration::default(),
            consent: None,
            store: None,
            clock: Arc::new(SystemClock),
            random: Arc::new(OsRandom),
            request_ttl: Duration::from_secs(600),
            code_ttl: Duration::from_secs(60),
            access_ttl: Duration::from_secs(3600),
            idle_limit: Duration::from_hours(2160),
            max_lifetime: None,
            unused_client_after: Duration::from_hours(24),
            keep_ended: Duration::from_hours(720),
            base_path: "/oauth".to_owned(),
            errors: Vec::new(),
            #[cfg(feature = "client-metadata")]
            allow_private_metadata: false,
        }
    }

    /// The issuer.
    #[must_use]
    pub fn issuer(&self) -> &Url {
        &self.inner.issuer
    }

    /// The declared scopes.
    #[must_use]
    pub fn catalog(&self) -> &Arc<ScopeCatalog> {
        &self.inner.catalog
    }

    /// The resources tokens may be issued for.
    #[must_use]
    pub fn resources(&self) -> Vec<Url> {
        self.inner.resources.read().map_or_default(|r| r.clone())
    }

    /// Add a resource after building (used by `McpApp`).
    ///
    /// # Errors
    /// [`AuthzError::Config`] for a resource that is not https or loopback http.
    pub fn add_resource(&self, resource: Url) -> Result<()> {
        let resource = canonical_resource(resource)?;
        let mut list = self
            .inner
            .resources
            .write()
            .map_err(|_| AuthzError::Config("resource list lock poisoned".into()))?;
        if !list.contains(&resource) {
            list.push(resource);
        }
        drop(list);
        Ok(())
    }

    /// Where the OAuth endpoints live, from the origin.
    #[must_use]
    pub fn base_path(&self) -> &str {
        &self.inner.base_path
    }

    pub(crate) fn origin(&self) -> String {
        self.inner.issuer.origin().ascii_serialization()
    }

    fn endpoint(&self, name: &str) -> String {
        format!("{}{}/{name}", self.origin(), self.inner.base_path)
    }

    /// The protected-resource metadata URL for `resource` (RFC 9728 §3.1).
    #[must_use]
    pub fn resource_metadata_url(&self, resource: &Url) -> String {
        let path = resource.path().trim_end_matches('/');
        format!(
            "{}/.well-known/oauth-protected-resource{path}",
            resource.origin().ascii_serialization()
        )
    }

    pub(crate) fn find_resource(&self, text: Option<&str>) -> Result<Url> {
        let list = self.resources();
        match text {
            None if list.len() == 1 => Ok(list[0].clone()),
            None => Err(AuthzError::InvalidTarget),
            Some(text) => {
                let url = Url::parse(text).map_err(|_| AuthzError::InvalidTarget)?;
                list.into_iter()
                    .find(|r| same_resource(r, &url))
                    .ok_or(AuthzError::InvalidTarget)
            }
        }
    }

    fn now(&self) -> SystemTime {
        self.inner.clock.now()
    }

    fn rng(&self) -> &dyn RandomSource {
        &*self.inner.random
    }

    fn store(&self) -> &dyn DynStore {
        &*self.inner.store
    }

    // ---- registration ----

    /// Register a public client (RFC 7591).
    ///
    /// # Errors
    /// `invalid_redirect_uri`, `invalid_client_metadata`, or `invalid_request` when dynamic
    /// registration is off.
    pub async fn register(&self, request: ClientRegistration) -> Result<Client> {
        let span = tracing::info_span!(
            "authz.register",
            mode = "dynamic",
            outcome = tracing::field::Empty
        );
        let result = self.register_inner(request).instrument(span.clone()).await;
        span.record("outcome", metrics::outcome(&result));
        metrics::add(
            "mbr_authz.registrations",
            &[("mode", "dynamic"), ("outcome", metrics::outcome(&result))],
        );
        result
    }

    async fn register_inner(&self, request: ClientRegistration) -> Result<Client> {
        if !self.inner.registration.dynamic() {
            return Err(AuthzError::InvalidRequest(
                "dynamic registration is turned off",
            ));
        }
        if let Some(method) = &request.token_endpoint_auth_method
            && method != "none"
        {
            return Err(AuthzError::InvalidClientMetadata(
                "only public clients (token_endpoint_auth_method none) may register",
            ));
        }
        if let Some(types) = &request.grant_types
            && types
                .iter()
                .any(|t| t != "authorization_code" && t != "refresh_token")
        {
            return Err(AuthzError::InvalidClientMetadata(
                "grant_types may hold only authorization_code and refresh_token",
            ));
        }
        if let Some(types) = &request.response_types
            && types.iter().any(|t| t != "code")
        {
            return Err(AuthzError::InvalidClientMetadata(
                "response_types may hold only code",
            ));
        }
        let redirect_uris = parse_redirects(&request.redirect_uris)?;
        let name = match request.client_name {
            Some(name) => {
                check_client_name(&name)?;
                name
            }
            None => redirect_uris[0].host_str().unwrap_or("client").to_owned(),
        };
        let client = Client {
            id: random_id(self.rng(), 24),
            name,
            redirect_uris,
            kind: ClientKind::Dynamic,
            created_at: self.now(),
        };
        self.store().put_client(&client).await?;
        Ok(client)
    }

    /// Add a client directly (for example a first-party app), bypassing registration.
    ///
    /// # Errors
    /// `invalid_redirect_uri` or `invalid_client_metadata`; store failures.
    pub async fn add_client(
        &self,
        id: impl Into<String>,
        name: impl Into<String>,
        redirect_uris: &[&str],
    ) -> Result<Client> {
        let name = name.into();
        check_client_name(&name)?;
        let uris: Vec<String> = redirect_uris.iter().map(|s| (*s).to_owned()).collect();
        let client = Client {
            id: id.into(),
            name,
            redirect_uris: parse_redirects(&uris)?,
            kind: ClientKind::Dynamic,
            created_at: self.now(),
        };
        self.store().put_client(&client).await?;
        Ok(client)
    }

    pub(crate) async fn resolve_client(&self, id: &str) -> Result<Option<Client>> {
        #[cfg(feature = "client-metadata")]
        if self.inner.registration.documents() && self.inner.fetcher.accepts(id) {
            return self
                .inner
                .fetcher
                .resolve(id, self.store(), self.now())
                .await
                .map(Some);
        }
        let client = self.store().client(id).await?;
        Ok(client.filter(|c| c.kind == ClientKind::Dynamic || self.inner.registration.documents()))
    }

    // ---- authorize ----

    /// Check an authorization request and park it for consent.
    pub async fn authorize(&self, params: AuthorizeParams) -> AuthorizeOutcome {
        let span = tracing::info_span!(
            "authz.authorize",
            client_id = params.client_id.as_deref().unwrap_or(""),
            outcome = tracing::field::Empty
        );
        let outcome = self.authorize_inner(params).instrument(span.clone()).await;
        let label = match &outcome {
            AuthorizeOutcome::Consent(_) => "consent",
            AuthorizeOutcome::RedirectError(_) => "redirect_error",
            AuthorizeOutcome::ShowError { .. } => "show_error",
        };
        span.record("outcome", label);
        metrics::add("mbr_authz.authorizations", &[("outcome", label)]);
        outcome
    }

    fn show(&self, error: AuthzError) -> AuthorizeOutcome {
        let page = self.inner.consent.error_page(&error);
        AuthorizeOutcome::ShowError { error, page }
    }

    async fn authorize_inner(&self, p: AuthorizeParams) -> AuthorizeOutcome {
        let Some(client_id) = p.client_id.as_deref().filter(|s| !s.is_empty()) else {
            return self.show(AuthzError::InvalidRequest("client_id is required"));
        };
        let client = match self.resolve_client(client_id).await {
            Ok(Some(c)) => c,
            Ok(None) => return self.show(AuthzError::InvalidClient("unknown client")),
            Err(e) => return self.show(e),
        };
        let redirect_uri = match p.redirect_uri.as_deref() {
            Some(text) => match Url::parse(text) {
                Ok(url) if redirect::find(&client.redirect_uris, &url).is_some() => url,
                _ => {
                    return self.show(AuthzError::InvalidRedirectUri(
                        "redirect_uri is not registered for this client",
                    ));
                }
            },
            None if client.redirect_uris.len() == 1 => client.redirect_uris[0].clone(),
            None => {
                return self.show(AuthzError::InvalidRequest(
                    "redirect_uri is required when a client registered more than one",
                ));
            }
        };
        // From here the redirect address is trusted: errors go back to the client.
        let state = p.state.clone();
        let back = redirect_uri.clone();
        let fail = |e: AuthzError| {
            AuthorizeOutcome::RedirectError(self.error_redirect(&back, &e, state.as_deref()))
        };
        if let Some(s) = &p.state
            && let Err(e) = check_state(s)
        {
            return self.show(e);
        }
        if p.response_type.as_deref() != Some("code") {
            return fail(AuthzError::InvalidRequest("response_type must be code"));
        }
        let Some(challenge) = p.code_challenge.as_deref() else {
            return fail(AuthzError::InvalidRequest("code_challenge is required"));
        };
        if p.code_challenge_method.as_deref() != Some("S256") {
            return fail(AuthzError::InvalidRequest(
                "code_challenge_method must be S256",
            ));
        }
        if let Err(e) = check_challenge(challenge) {
            return fail(e);
        }
        let resource = match self.find_resource(p.resource.as_deref()) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let scopes = match p.scope.as_deref().map(ScopeSet::parse).transpose() {
            Ok(Some(s)) if !s.is_empty() => s,
            Ok(_) => self.inner.catalog.defaults(),
            Err(e) => return fail(e),
        };
        if scopes.is_empty() {
            return fail(AuthzError::InvalidScope(
                "no scope requested and no default scope",
            ));
        }
        if let Err(e) = self.inner.catalog.check_declared(&scopes) {
            return fail(e);
        }
        let request = AuthorizationRequest {
            id: random_id(self.rng(), 24),
            client_id: client.id.clone(),
            redirect_uri,
            scopes,
            resource,
            code_challenge: challenge.to_owned(),
            state: p.state,
            expires_at: self.now() + self.inner.request_ttl,
        };
        if let Err(e) = self.store().put_request(&request).await {
            return fail(e.into());
        }
        let view = self.view(&request, &client, &ScopeSet::new());
        AuthorizeOutcome::Consent(self.inner.consent.start(&view))
    }

    fn view(
        &self,
        request: &AuthorizationRequest,
        client: &Client,
        granted: &ScopeSet,
    ) -> ConsentRequest {
        ConsentRequest {
            id: request.id.clone(),
            client_id: client.id.clone(),
            client_name: client.name.clone(),
            client_host: request
                .redirect_uri
                .host_str()
                .unwrap_or_default()
                .to_owned(),
            scopes: request
                .scopes
                .iter()
                .map(|id| ScopeLine {
                    id: id.to_owned(),
                    description: self
                        .inner
                        .catalog
                        .get(id)
                        .map_or_default(|s| s.description.clone()),
                    already_granted: granted.contains(id),
                })
                .collect(),
            resource: request.resource.clone(),
        }
    }

    /// What the consent page shows for a pending request. With `subject`, scopes this person
    /// already granted to the client are marked (step-up, research R15).
    ///
    /// # Errors
    /// `invalid_request` for an unknown or expired request.
    pub async fn consent_view(
        &self,
        request_id: &str,
        subject: Option<&str>,
    ) -> Result<ConsentRequest> {
        let request = self
            .store()
            .peek_request(request_id)
            .await?
            .filter(|r| r.expires_at > self.now())
            .ok_or(AuthzError::InvalidRequest(
                "unknown or expired authorization request",
            ))?;
        let client = self
            .store()
            .client(&request.client_id)
            .await?
            .ok_or(AuthzError::InvalidClient("unknown client"))?;
        let granted = match subject {
            Some(subject) => self
                .store()
                .active_grant_for(subject, &client.id, &request.resource)
                .await?
                .map_or_default(|g| g.scopes),
            None => ScopeSet::new(),
        };
        Ok(self.view(&request, &client, &granted))
    }

    fn error_redirect(&self, to: &Url, error: &AuthzError, state: Option<&str>) -> Url {
        let mut url = to.clone();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair(
                "error",
                error.body()["error"].as_str().unwrap_or("server_error"),
            );
            q.append_pair("error_description", &error.to_string());
            if let Some(state) = state {
                q.append_pair("state", state);
            }
            q.append_pair("iss", self.inner.issuer.as_str());
        }
        url
    }

    // ---- decide ----

    /// Record the person's decision and return where to send them.
    ///
    /// # Errors
    /// `invalid_request` for an unknown, used or expired request, or bad approval data;
    /// `invalid_scope` when approving scopes that weren't requested.
    pub async fn decide(&self, request_id: &str, decision: Decision) -> Result<Url> {
        let span = tracing::info_span!(
            "authz.decide",
            client_id = tracing::field::Empty,
            outcome = tracing::field::Empty
        );
        let result = self
            .decide_inner(request_id, decision, &span)
            .instrument(span.clone())
            .await;
        span.record("outcome", metrics::outcome(&result));
        result
    }

    async fn decide_inner(
        &self,
        request_id: &str,
        decision: Decision,
        span: &tracing::Span,
    ) -> Result<Url> {
        let request =
            self.store()
                .take_request(request_id)
                .await?
                .ok_or(AuthzError::InvalidRequest(
                    "unknown or already decided authorization request",
                ))?;
        span.record("client_id", request.client_id.as_str());
        let now = self.now();
        if request.expires_at <= now {
            return Err(AuthzError::InvalidRequest(
                "the authorization request expired",
            ));
        }
        let (subject, scopes, extra) = match decision {
            Decision::Deny => {
                return Ok(self.error_redirect(
                    &request.redirect_uri,
                    &AuthzError::AccessDenied,
                    request.state.as_deref(),
                ));
            }
            Decision::Approve {
                subject,
                scopes,
                extra,
            } => (subject, scopes, extra),
        };
        check_subject(&subject)?;
        check_extra(&extra)?;
        let scopes = match scopes {
            None => request.scopes.clone(),
            Some(s) if !s.is_empty() && request.scopes.is_superset(&s) => s,
            Some(_) => {
                return Err(AuthzError::InvalidScope(
                    "approved scopes must be a non-empty subset of those requested",
                ));
            }
        };
        let previous = self
            .store()
            .active_grant_for(&subject, &request.client_id, &request.resource)
            .await?;
        let grant = Grant {
            id: random_id(self.rng(), 16),
            subject,
            client_id: request.client_id.clone(),
            scopes,
            resource: request.resource.clone(),
            extra,
            created_at: now,
            last_used_at: now,
            ended_at: None,
            end_reason: None,
        };
        let code_value = prefixed(self.rng(), CODE_PREFIX);
        let code = Code {
            hash: TokenHash::of(&code_value),
            grant_id: grant.id.clone(),
            client_id: request.client_id.clone(),
            redirect_uri: request.redirect_uri.clone(),
            resource: request.resource.clone(),
            code_challenge: request.code_challenge.clone(),
            expires_at: now + self.inner.code_ttl,
            consumed_at: None,
        };
        self.store().create_grant(&grant, &code).await?;
        if let Some(old) = previous {
            self.end_grant(&old.id, EndReason::Superseded).await?;
        }
        let mut url = request.redirect_uri.clone();
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("code", code_value.expose_secret());
            if let Some(state) = &request.state {
                q.append_pair("state", state);
            }
            q.append_pair("iss", self.inner.issuer.as_str());
        }
        Ok(url)
    }

    // ---- token ----

    /// Exchange a code for the grant's first tokens.
    ///
    /// # Errors
    /// `invalid_grant` for an unknown, expired, used or mismatched code; reuse ends the grant.
    pub async fn exchange_code(&self, req: CodeExchange) -> Result<TokenResponse> {
        let span = tracing::info_span!(
            "authz.token",
            grant_type = "authorization_code",
            client_id = req.client_id.as_str(),
            outcome = tracing::field::Empty
        );
        let result = self.exchange_inner(req).instrument(span.clone()).await;
        span.record("outcome", metrics::outcome(&result));
        metrics::add(
            "mbr_authz.tokens",
            &[
                ("grant_type", "authorization_code"),
                ("outcome", metrics::outcome(&result)),
            ],
        );
        result
    }

    async fn exchange_inner(&self, req: CodeExchange) -> Result<TokenResponse> {
        let now = self.now();
        let code = match self
            .store()
            .take_code(&TokenHash::of(&req.code), now)
            .await?
        {
            CodeTake::Fresh(code) => code,
            CodeTake::Consumed { grant_id } => {
                tracing::warn!(grant_id, "authorization code reused: ending the grant");
                metrics::add("mbr_authz.reuse_detected", &[("kind", "code")]);
                self.end_grant(&grant_id, EndReason::CodeReuse).await?;
                return Err(AuthzError::InvalidGrant("the code was already used"));
            }
            CodeTake::Unknown => return Err(AuthzError::InvalidGrant("unknown code")),
        };
        if code.expires_at <= now {
            return Err(AuthzError::InvalidGrant("the code expired"));
        }
        if !ct_eq(&code.client_id, &req.client_id) {
            return Err(AuthzError::InvalidGrant(
                "the code was issued to another client",
            ));
        }
        if code.redirect_uri.as_str() != req.redirect_uri
            && Url::parse(&req.redirect_uri).ok().as_ref() != Some(&code.redirect_uri)
        {
            return Err(AuthzError::InvalidGrant("redirect_uri does not match"));
        }
        let verifier = req.code_verifier.expose_secret();
        if !valid_verifier(verifier) {
            return Err(AuthzError::InvalidGrant("malformed code_verifier"));
        }
        let challenge = Verifier::from_raw(verifier).challenge();
        if !ct_eq(challenge.as_str(), &code.code_challenge) {
            return Err(AuthzError::InvalidGrant("code_verifier does not match"));
        }
        if let Some(r) = &req.resource {
            let url = Url::parse(r).map_err(|_| AuthzError::InvalidTarget)?;
            if !same_resource(&code.resource, &url) {
                return Err(AuthzError::InvalidTarget);
            }
        }
        let grant = self
            .store()
            .grant(&code.grant_id)
            .await?
            .filter(Grant::is_active)
            .ok_or(AuthzError::InvalidGrant("the grant has ended"))?;
        let (response, access, refresh) = self.mint(&grant, &grant.scopes, now);
        self.store().issue(&access, &refresh).await?;
        Ok(response)
    }

    fn mint(
        &self,
        grant: &Grant,
        scopes: &ScopeSet,
        now: SystemTime,
    ) -> (TokenResponse, TokenRecord, TokenRecord) {
        let access_value = prefixed(self.rng(), ACCESS_PREFIX);
        let refresh_value = prefixed(self.rng(), REFRESH_PREFIX);
        let access = TokenRecord {
            hash: TokenHash::of(&access_value),
            kind: TokenKind::Access,
            grant_id: grant.id.clone(),
            scopes: scopes.clone(),
            expires_at: Some(now + self.inner.access_ttl),
            rotated_at: None,
        };
        let refresh = TokenRecord {
            hash: TokenHash::of(&refresh_value),
            kind: TokenKind::Refresh,
            grant_id: grant.id.clone(),
            scopes: scopes.clone(),
            expires_at: None,
            rotated_at: None,
        };
        let response = TokenResponse {
            access_token: access_value,
            expires_in: secs(self.inner.access_ttl),
            refresh_token: refresh_value,
            scope: scopes.clone(),
        };
        (response, access, refresh)
    }

    /// Rotate a refresh token. Presenting a rotated one ends the grant.
    ///
    /// # Errors
    /// `invalid_grant` (unknown, reused, other client, ended grant), `invalid_scope` (wider).
    pub async fn refresh(&self, req: RefreshRequest) -> Result<TokenResponse> {
        let span = tracing::info_span!(
            "authz.token",
            grant_type = "refresh_token",
            client_id = req.client_id.as_str(),
            outcome = tracing::field::Empty
        );
        let result = self.refresh_inner(req).instrument(span.clone()).await;
        span.record("outcome", metrics::outcome(&result));
        metrics::add(
            "mbr_authz.tokens",
            &[
                ("grant_type", "refresh_token"),
                ("outcome", metrics::outcome(&result)),
            ],
        );
        result
    }

    async fn refresh_inner(&self, req: RefreshRequest) -> Result<TokenResponse> {
        let now = self.now();
        let old = TokenHash::of(&req.refresh_token);
        let grant_id = self
            .store()
            .token_grant(&old)
            .await?
            .ok_or(AuthzError::InvalidGrant("unknown refresh token"))?;
        let grant = self
            .store()
            .grant(&grant_id)
            .await?
            .ok_or(AuthzError::InvalidGrant("unknown refresh token"))?;
        if !ct_eq(&grant.client_id, &req.client_id) {
            return Err(AuthzError::InvalidGrant(
                "the token was issued to another client",
            ));
        }
        if grant.is_active()
            && let Some(reason) = self.lapsed(&grant, now)
        {
            self.end_grant(&grant.id, reason).await?;
            return Err(AuthzError::InvalidGrant("the grant has ended"));
        }
        if let Some(r) = &req.resource {
            let url = Url::parse(r).map_err(|_| AuthzError::InvalidTarget)?;
            if !same_resource(&grant.resource, &url) {
                return Err(AuthzError::InvalidTarget);
            }
        }
        let narrow = match req.scope.as_deref().map(ScopeSet::parse).transpose()? {
            Some(s) if !s.is_empty() => {
                if !grant.scopes.is_superset(&s) {
                    return Err(AuthzError::InvalidScope(
                        "a refresh may not widen the grant",
                    ));
                }
                Some(s)
            }
            _ => None,
        };
        let scopes = narrow.clone().unwrap_or_else(|| grant.scopes.clone());
        let (response, access, refresh) = self.mint(&grant, &scopes, now);
        match self
            .store()
            .rotate_refresh(&old, &access, &refresh, narrow.as_ref(), now)
            .await?
        {
            Rotation::Rotated(_) => {
                self.store().touch_grant(&grant.id, now).await?;
                Ok(response)
            }
            Rotation::Reused { grant_id } => {
                tracing::warn!(grant_id, "refresh token reused: ending the grant");
                metrics::add("mbr_authz.reuse_detected", &[("kind", "refresh")]);
                self.end_grant(&grant_id, EndReason::RefreshReuse).await?;
                Err(AuthzError::InvalidGrant(
                    "the refresh token was already used",
                ))
            }
            Rotation::Unknown => Err(AuthzError::InvalidGrant("the grant has ended")),
        }
    }

    fn lapsed(&self, grant: &Grant, now: SystemTime) -> Option<EndReason> {
        if self
            .inner
            .max_lifetime
            .is_some_and(|max| now.duration_since(grant.created_at).is_ok_and(|d| d > max))
        {
            return Some(EndReason::MaxLifetime);
        }
        if now
            .duration_since(grant.last_used_at)
            .is_ok_and(|d| d > self.inner.idle_limit)
        {
            return Some(EndReason::Idle);
        }
        None
    }

    // ---- revoke ----

    /// RFC 7009: end the grant of any token. Unknown tokens get the same answer.
    ///
    /// # Errors
    /// Store failures only.
    pub async fn revoke_token(&self, token: &SecretString) -> Result<()> {
        let span = tracing::info_span!(
            "authz.revoke",
            source = "client",
            outcome = tracing::field::Empty
        );
        let result = async {
            if let Some(grant_id) = self.store().token_grant(&TokenHash::of(token)).await? {
                self.end_grant(&grant_id, EndReason::RevokedByClient)
                    .await?;
            }
            Ok(())
        }
        .instrument(span.clone())
        .await;
        span.record("outcome", metrics::outcome(&result));
        metrics::add("mbr_authz.revocations", &[("source", "client")]);
        result
    }

    /// End a grant from the service side (a settings page's "disconnect").
    ///
    /// # Errors
    /// Store failures only.
    pub async fn revoke_grant(&self, grant_id: &str) -> Result<()> {
        let span = tracing::info_span!(
            "authz.revoke",
            source = "service",
            outcome = tracing::field::Empty
        );
        let result = self
            .end_grant(grant_id, EndReason::RevokedByService)
            .instrument(span.clone())
            .await;
        span.record("outcome", metrics::outcome(&result));
        metrics::add("mbr_authz.revocations", &[("source", "service")]);
        result
    }

    /// End a grant for `reason`, clearing this process's cache.
    async fn end_grant(&self, grant_id: &str, reason: EndReason) -> Result<()> {
        self.store().end_grant(grant_id, reason, self.now()).await?;
        if let Ok(mut cache) = self.inner.cache.lock() {
            cache.retain(|_, e| e.identity.grant_id != grant_id);
        }
        Ok(())
    }

    /// A person's active grants, newest first.
    ///
    /// # Errors
    /// Store failures only.
    pub async fn grants_for(&self, subject: &str) -> Result<Vec<GrantSummary>> {
        Ok(self.store().grants_for(subject).await?)
    }

    // ---- verify ----

    /// Check an access token for `resource`.
    ///
    /// # Errors
    /// `invalid_token` for an unknown, expired, revoked or other-resource token.
    pub async fn verify(&self, token: &SecretString, resource: &Url) -> Result<GrantIdentity> {
        let span = tracing::debug_span!(
            "authz.verify",
            cached = tracing::field::Empty,
            outcome = tracing::field::Empty
        );
        let result = self
            .verify_inner(token, resource, &span)
            .instrument(span.clone())
            .await;
        span.record("outcome", metrics::outcome(&result));
        result
    }

    async fn verify_inner(
        &self,
        token: &SecretString,
        resource: &Url,
        span: &tracing::Span,
    ) -> Result<GrantIdentity> {
        let value = token.expose_secret();
        if !value.starts_with(ACCESS_PREFIX) || value.len() > 128 {
            return Err(AuthzError::InvalidToken);
        }
        let hash = TokenHash::of(token);
        let now = self.now();
        let instant = self.inner.clock.instant();
        if let Ok(cache) = self.inner.cache.lock()
            && let Some(e) = cache.get(hash.as_str())
            && instant.duration_since(e.at) < CACHE_TTL
            && e.expires_at > now
        {
            span.record("cached", true);
            return if same_resource(&e.identity.resource, resource) {
                Ok(e.identity.clone())
            } else {
                Err(AuthzError::InvalidToken)
            };
        }
        span.record("cached", false);
        let (record, grant) = self
            .store()
            .access(&hash)
            .await?
            .ok_or(AuthzError::InvalidToken)?;
        let expires_at = record.expires_at.ok_or(AuthzError::InvalidToken)?;
        if expires_at <= now || !grant.is_active() {
            return Err(AuthzError::InvalidToken);
        }
        if let Some(reason) = self.lapsed(&grant, now) {
            self.end_grant(&grant.id, reason).await?;
            return Err(AuthzError::InvalidToken);
        }
        if now
            .duration_since(grant.last_used_at)
            .is_ok_and(|d| d >= TOUCH_EVERY)
        {
            self.store().touch_grant(&grant.id, now).await?;
        }
        let client_name = self
            .store()
            .client(&grant.client_id)
            .await?
            .map_or_else(|| grant.client_id.clone(), |c| c.name);
        let identity = GrantIdentity {
            subject: grant.subject,
            client_id: grant.client_id,
            client_name,
            scopes: record.scopes,
            grant_id: grant.id,
            resource: grant.resource,
            extra: grant.extra,
            catalog: Arc::clone(&self.inner.catalog),
        };
        if let Ok(mut cache) = self.inner.cache.lock() {
            if cache.len() >= CACHE_MAX {
                cache.retain(|_, e| instant.duration_since(e.at) < CACHE_TTL);
                if cache.len() >= CACHE_MAX
                    && let Some(oldest) = cache
                        .iter()
                        .min_by_key(|(_, e)| e.at)
                        .map(|(k, _)| k.clone())
                {
                    cache.remove(&oldest);
                }
            }
            cache.insert(
                hash.as_str().to_owned(),
                CacheEntry {
                    identity: identity.clone(),
                    at: instant,
                    expires_at,
                },
            );
        }
        if same_resource(&identity.resource, resource) {
            Ok(identity)
        } else {
            Err(AuthzError::InvalidToken)
        }
    }

    // ---- housekeeping ----

    /// Delete what has expired and end what has lapsed. Run it on a timer.
    ///
    /// # Errors
    /// Store failures only.
    pub async fn sweep(&self) -> Result<SweepReport> {
        let policy = SweepPolicy {
            idle_limit: self.inner.idle_limit,
            max_lifetime: self.inner.max_lifetime,
            unused_client_after: self.inner.unused_client_after,
            keep_ended: self.inner.keep_ended,
        };
        let report = self.store().sweep(self.now(), &policy).await?;
        tracing::debug!(?report, "authorization server swept");
        Ok(report)
    }

    // ---- metadata ----

    /// The RFC 8414 authorization server metadata.
    #[must_use]
    pub fn metadata(&self) -> Value {
        let mut doc = json!({
            "issuer": self.inner.issuer.as_str().trim_end_matches('/'),
            "authorization_endpoint": self.endpoint("authorize"),
            "token_endpoint": self.endpoint("token"),
            "revocation_endpoint": self.endpoint("revoke"),
            "scopes_supported": self.inner.catalog.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            "response_types_supported": ["code"],
            "response_modes_supported": ["query"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "revocation_endpoint_auth_methods_supported": ["none"],
            "authorization_response_iss_parameter_supported": true,
        });
        if self.inner.registration.dynamic() {
            doc["registration_endpoint"] = json!(self.endpoint("register"));
        }
        if self.inner.registration.documents() {
            doc["client_id_metadata_document_supported"] = json!(true);
        }
        doc
    }

    /// The RFC 9728 protected-resource metadata for `resource`, or `None` if it isn't one.
    #[must_use]
    pub fn protected_resource_metadata(&self, resource: &Url) -> Option<Value> {
        let resource = self
            .resources()
            .into_iter()
            .find(|r| same_resource(r, resource))?;
        Some(json!({
            "resource": resource.as_str(),
            "authorization_servers": [self.inner.issuer.as_str().trim_end_matches('/')],
            "scopes_supported": self.inner.catalog.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            "bearer_methods_supported": ["header"],
        }))
    }

    /// The resource whose metadata path is `path` (the part after
    /// `/.well-known/oauth-protected-resource`).
    #[must_use]
    pub fn resource_for_metadata_path(&self, path: &str) -> Option<Url> {
        let path = path.trim_end_matches('/');
        self.resources()
            .into_iter()
            .find(|r| r.path().trim_end_matches('/') == path)
    }

    /// The issuer's path, for the RFC 8414 well-known suffix.
    #[must_use]
    pub fn issuer_path(&self) -> &str {
        self.inner.issuer.path().trim_end_matches('/')
    }

    /// The scopes a client is told to ask for when it has none: the defaults.
    #[must_use]
    pub fn default_scopes(&self) -> ScopeSet {
        self.inner.catalog.defaults()
    }
}

/// Two resource URLs name the same resource: equal, ignoring one trailing slash.
pub(crate) fn same_resource(a: &Url, b: &Url) -> bool {
    a == b || a.as_str().trim_end_matches('/') == b.as_str().trim_end_matches('/')
}

fn parse_redirects(uris: &[String]) -> Result<Vec<Url>> {
    if !limits::REDIRECT_URIS.contains(&uris.len()) {
        return Err(AuthzError::InvalidRedirectUri(
            "register 1–10 redirect_uris",
        ));
    }
    let mut out = Vec::with_capacity(uris.len());
    for text in uris {
        let url = Url::parse(text)
            .map_err(|_| AuthzError::InvalidRedirectUri("a redirect_uri is not a URL"))?;
        redirect::check_registrable(&url)?;
        out.push(url);
    }
    Ok(out)
}
