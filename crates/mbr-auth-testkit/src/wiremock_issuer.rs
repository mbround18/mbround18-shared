//! An HTTP `OpenID` issuer in front of a [`FakeProvider`], for adapters that really speak HTTP.
//!
//! `start(&fake)` mounts, on a fresh `wiremock` server:
//!
//! | Path | Behaviour |
//! |---|---|
//! | `/.well-known/openid-configuration` | discovery with `issuer` = the mock's base URL |
//! | `/jwks` | the fake's current key set; counted; [`MockIssuer::set_jwks_status`] forces failures |
//! | `/authorize` | binds `state`/`nonce`/`code_challenge`, stages a code and 302s to `redirect_uri` |
//! | `/token` | `authorization_code` (checks `code_verifier`) and `refresh_token` grants |
//! | `/userinfo` | the claims of the bearer token |
//! | `/logout` | 302 to `post_logout_redirect_uri` |
//!
//! Tokens the mock issues carry `iss` = the mock's base URL, so an adapter that discovers the
//! mock verifies them like any other issuer.
//!
//! ## Where the nonce comes from
//! A real `IdP` learns the nonce at `/authorize` and binds it to the code. Browser-driven tests go
//! through `/authorize` (see `SessionJar::login`), so the mock binds the nonce there. The provider
//! conformance suite instead calls `exchange` directly with the deterministic pending logins from
//! `conformance::provider::pending(clock, seed)`; the mock precomputes those for seeds `0..=64`
//! and recognises them by the `code_challenge` their `code_verifier` hashes to. A token request
//! whose verifier matches neither gets an ID token without a nonce, which the adapter must reject.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_auth_core::{Claims, PendingLogin, pkce};
use mbr_testkit::FakeRandom;
use secrecy::ExposeSecret as _;
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::claims::ClaimsBuilder;
use crate::fake_provider::{FakeProvider, StagedError, TOKEN_TTL};

/// How many deterministic conformance pendings the mock recognises.
const KNOWN_SEEDS: u64 = 64;

/// A token request as the mock saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenRequest {
    /// `grant_type`.
    pub grant_type: String,
    /// `code`, for authorization-code grants.
    pub code: Option<String>,
    /// `code_verifier`, for authorization-code grants.
    pub code_verifier: Option<String>,
    /// `redirect_uri`.
    pub redirect_uri: Option<String>,
    /// `refresh_token`, for refresh grants.
    pub refresh_token: Option<String>,
    /// The `client_id`, from the body or HTTP Basic.
    pub client_id: Option<String>,
    /// Whether a client secret was presented (body or Basic).
    pub has_secret: bool,
}

#[derive(Default)]
struct Bindings {
    /// `code_challenge` → nonce, for codes bound at `/authorize` and the known conformance pendings.
    nonce_by_challenge: HashMap<String, String>,
    /// `code` → `code_challenge`, for codes handed out by `/authorize`.
    challenge_by_code: HashMap<String, String>,
    /// Claims the next `/authorize` stages (defaults to `alice`).
    next_login: Option<Claims>,
    last_token_request: Option<TokenRequest>,
    login_counter: u64,
}

pub(crate) struct Shared {
    pub(crate) fake: FakeProvider,
    pub(crate) base: Url,
    pub(crate) flavor: Flavor,
    jwks_status: AtomicU16,
    jwks_fetches: AtomicU64,
    bindings: Mutex<Bindings>,
}

impl Shared {
    pub(crate) fn new(fake: &FakeProvider, base: Url, flavor: Flavor) -> Self {
        let mut bindings = Bindings::default();
        for seed in 0..=KNOWN_SEEDS {
            let pending =
                PendingLogin::new(&FakeRandom::from_seed(seed), fake.clock().as_ref(), "/");
            bindings.nonce_by_challenge.insert(
                pending.pkce_verifier.challenge().as_str().to_owned(),
                pending.nonce,
            );
        }
        Self {
            fake: fake.clone(),
            base,
            flavor,
            jwks_status: AtomicU16::new(200),
            jwks_fetches: AtomicU64::new(0),
            bindings: Mutex::new(bindings),
        }
    }

    fn bindings(&self) -> MutexGuard<'_, Bindings> {
        self.bindings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn issuer(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    pub(crate) fn endpoint(&self, name: &str) -> String {
        format!("{}/{name}", self.issuer())
    }

    /// Issue the token-endpoint JSON for `claims`, stamping the mock's issuer and the bound nonce.
    ///
    /// The OIDC flavour answers with the three tokens; the OAuth flavours answer the way their
    /// provider does (GitHub: access token only; Discord: access + refresh), carrying the claims
    /// inside the access token so the profile endpoints can answer from them.
    fn issue(&self, mut claims: Claims, nonce: Option<&str>) -> Value {
        claims.insert("iss".into(), json!(self.issuer()));
        if let (None, Some(n)) = (claims.get("nonce"), nonce) {
            claims.insert("nonce".into(), json!(n));
        }
        let refresh = self.fake.mint_refresh_token(claims.clone());
        let id_token = self.fake.id_token(claims.clone());
        let mut access = claims;
        access.remove("nonce");
        let access_token = self.fake.access_token(access);
        match self.flavor {
            Flavor::Oidc => json!({
                "access_token": access_token.expose_secret(),
                "token_type": "Bearer",
                "expires_in": TOKEN_TTL.as_secs(),
                "refresh_token": refresh,
                "id_token": id_token.expose_secret(),
                "scope": "openid profile email",
            }),
            Flavor::GitHub => json!({
                "access_token": access_token.expose_secret(),
                "token_type": "bearer",
                "scope": "read:user,user:email",
            }),
            Flavor::Discord => json!({
                "access_token": access_token.expose_secret(),
                "token_type": "Bearer",
                "expires_in": TOKEN_TTL.as_secs(),
                "refresh_token": refresh,
                "scope": "identify email",
            }),
        }
    }
}

/// Which provider the mock imitates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    /// An `OpenID` issuer: discovery, JWKS, ID tokens. See [`start`].
    Oidc,
    /// GitHub's OAuth app endpoints. See [`crate::wiremock_oauth::start_oauth`].
    GitHub,
    /// Discord's `OAuth2` endpoints. See [`crate::wiremock_oauth::start_oauth`].
    Discord,
}

/// Handle to the running mock. Dropping it stops the server.
pub struct MockIssuer {
    pub(crate) server: MockServer,
    pub(crate) shared: Arc<Shared>,
}

impl std::fmt::Debug for MockIssuer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockIssuer")
            .field("base", &self.shared.base.as_str())
            .finish_non_exhaustive()
    }
}

/// Start a mock issuer serving `fake`.
///
/// # Panics
/// When the wiremock server cannot bind a loopback port.
pub async fn start(fake: &FakeProvider) -> MockIssuer {
    let server = MockServer::start().await;
    let base = Url::parse(&server.uri()).unwrap_or_else(|e| panic!("wiremock uri: {e}"));
    let shared = Arc::new(Shared::new(fake, base, Flavor::Oidc));

    mount(
        &server,
        "GET",
        "/.well-known/openid-configuration",
        Discovery(Arc::clone(&shared)),
    )
    .await;
    mount(&server, "GET", "/jwks", Jwks(Arc::clone(&shared))).await;
    mount(&server, "GET", "/authorize", Authorize(Arc::clone(&shared))).await;
    mount(&server, "POST", "/token", Token(Arc::clone(&shared))).await;
    mount(&server, "GET", "/userinfo", UserInfo).await;
    mount(&server, "GET", "/logout", Logout).await;
    MockIssuer { server, shared }
}

pub(crate) async fn mount(
    server: &MockServer,
    verb: &str,
    route: &str,
    responder: impl Respond + 'static,
) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(responder)
        .mount(server)
        .await;
}

impl MockIssuer {
    /// Which provider this mock imitates.
    #[must_use]
    pub fn flavor(&self) -> Flavor {
        self.shared.flavor
    }

    /// The issuer URL adapters should be configured with (no trailing slash in `issuer`).
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.shared.base
    }

    /// The issuer string as it appears in `iss`.
    #[must_use]
    pub fn issuer(&self) -> &str {
        self.shared.issuer()
    }

    /// `<base>/<path>`.
    ///
    /// # Panics
    /// When `path` does not form a valid URL.
    #[must_use]
    pub fn url(&self, path: &str) -> Url {
        Url::parse(&self.shared.endpoint(path.trim_start_matches('/')))
            .unwrap_or_else(|e| panic!("mock url: {e}"))
    }

    /// The underlying server, for extra mounts.
    #[must_use]
    pub const fn server(&self) -> &MockServer {
        &self.server
    }

    /// The fake behind the mock.
    #[must_use]
    pub fn fake(&self) -> &FakeProvider {
        &self.shared.fake
    }

    /// Status `/jwks` answers with (200 by default). Any other value answers with an empty body.
    pub fn set_jwks_status(&self, status: u16) {
        self.shared.jwks_status.store(status, Ordering::SeqCst);
    }

    /// How many times `/jwks` was requested.
    #[must_use]
    pub fn fetch_count(&self) -> u64 {
        self.shared.jwks_fetches.load(Ordering::SeqCst)
    }

    /// The most recent token request.
    #[must_use]
    pub fn last_token_request(&self) -> Option<TokenRequest> {
        self.shared.bindings().last_token_request.clone()
    }

    /// Claims the next `/authorize` logs in as (default: `alice`, member and admin).
    pub fn next_login(&self, claims: Claims) {
        self.shared.bindings().next_login = Some(claims);
    }

    /// Run the `/authorize` step in-process: bind the request's `state`, `nonce` and
    /// `code_challenge`, stage a code and return the redirect back to the client.
    ///
    /// Browser-simulating tests use this instead of a real HTTP hop; the mounted `/authorize`
    /// route does exactly the same.
    ///
    /// # Panics
    /// When `authorize_url` lacks `redirect_uri` or `state`.
    #[must_use]
    pub fn authorize(&self, authorize_url: &Url) -> Url {
        self.shared
            .authorize(authorize_url)
            .unwrap_or_else(|e| panic!("authorize: {e}"))
    }
}

pub(crate) fn query(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

fn default_login() -> Claims {
    ClaimsBuilder::new("alice")
        .email("alice@example.test")
        .name("Alice")
        .roles("roles", ["member", "admin"])
        .build()
}

impl Shared {
    fn authorize(&self, url: &Url) -> Result<Url, String> {
        let redirect = query(url, "redirect_uri").ok_or("missing redirect_uri")?;
        let state = query(url, "state").ok_or("missing state")?;
        let mut redirect = Url::parse(&redirect).map_err(|e| format!("redirect_uri: {e}"))?;
        let (code, claims) = {
            let mut b = self.bindings();
            b.login_counter += 1;
            let code = format!("code-login-{}", b.login_counter);
            if let Some(challenge) = query(url, "code_challenge") {
                if let Some(nonce) = query(url, "nonce") {
                    b.nonce_by_challenge.insert(challenge.clone(), nonce);
                }
                b.challenge_by_code.insert(code.clone(), challenge);
            }
            let claims = b.next_login.take();
            drop(b);
            (code, claims)
        };
        self.fake
            .stage_code(&code, claims.unwrap_or_else(default_login));
        redirect
            .query_pairs_mut()
            .append_pair("code", &code)
            .append_pair("state", &state);
        Ok(redirect)
    }
}

struct Discovery(Arc<Shared>);

impl Respond for Discovery {
    fn respond(&self, _req: &Request) -> ResponseTemplate {
        let end_session = self.0.fake.discovery()["end_session_endpoint"]
            .is_string()
            .then(|| self.0.endpoint("logout"));
        ResponseTemplate::new(200).set_body_json(json!({
            "issuer": self.0.issuer(),
            "authorization_endpoint": self.0.endpoint("authorize"),
            "token_endpoint": self.0.endpoint("token"),
            "userinfo_endpoint": self.0.endpoint("userinfo"),
            "jwks_uri": self.0.endpoint("jwks"),
            "end_session_endpoint": end_session,
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256", "ES256"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
            "scopes_supported": ["openid", "profile", "email", "offline_access"],
        }))
    }
}

struct Jwks(Arc<Shared>);

impl Respond for Jwks {
    fn respond(&self, _req: &Request) -> ResponseTemplate {
        self.0.jwks_fetches.fetch_add(1, Ordering::SeqCst);
        self.0.fake.record_fetch();
        let status = self.0.jwks_status.load(Ordering::SeqCst);
        if status == 200 {
            ResponseTemplate::new(200).set_body_json(self.0.fake.jwks())
        } else {
            ResponseTemplate::new(status)
        }
    }
}

pub(crate) struct Authorize(pub(crate) Arc<Shared>);

impl Respond for Authorize {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        match self.0.authorize(&req.url) {
            Ok(location) => ResponseTemplate::new(302).insert_header("location", location.as_str()),
            Err(reason) => ResponseTemplate::new(400).set_body_json(json!({
                "error": "invalid_request",
                "error_description": reason,
            })),
        }
    }
}

pub(crate) struct Token(pub(crate) Arc<Shared>);

fn form(body: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(body)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn basic_auth(req: &Request) -> Option<(String, bool)> {
    let header = req.headers.get("authorization")?.to_str().ok()?;
    let encoded = header.strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (id, secret) = text.split_once(':')?;
    Some((
        url::form_urlencoded::parse(id.as_bytes())
            .next()
            .map_or_else(|| id.to_owned(), |(k, _)| k.into_owned()),
        !secret.is_empty(),
    ))
}

fn oauth_error(status: u16, error: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "error": error }))
}

impl Token {
    fn authorization_code(&self, req: &TokenRequest) -> ResponseTemplate {
        let Some(code) = req.code.as_deref() else {
            return oauth_error(400, "invalid_request");
        };
        if let Some(verifier) = req.code_verifier.as_deref() {
            self.0.fake.record_code_verifier(verifier);
        }
        let challenge = req
            .code_verifier
            .as_deref()
            .map(|v| pkce::Verifier::from_raw(v).challenge().as_str().to_owned());
        let (bound_challenge, nonce) = {
            let b = self.0.bindings();
            let bound = b.challenge_by_code.get(code).cloned();
            let nonce = challenge
                .as_deref()
                .and_then(|c| b.nonce_by_challenge.get(c).cloned());
            drop(b);
            (bound, nonce)
        };
        if let Some(bound) = bound_challenge
            && challenge.as_deref() != Some(bound.as_str())
        {
            return oauth_error(400, "invalid_grant");
        }
        match self.0.fake.staged_code(code) {
            None | Some(Err(StagedError::Rejected)) => oauth_error(400, "invalid_grant"),
            Some(Err(StagedError::Transient)) => ResponseTemplate::new(503),
            Some(Err(StagedError::NotAMember) | Ok(_)) => {
                let claims = match self.0.fake.staged_code(code) {
                    Some(Ok(c)) => c,
                    _ => ClaimsBuilder::new("mallory").build(),
                };
                ResponseTemplate::new(200).set_body_json(self.0.issue(claims, nonce.as_deref()))
            }
        }
    }

    fn refresh(&self, req: &TokenRequest) -> ResponseTemplate {
        let Some(token) = req.refresh_token.as_deref() else {
            return oauth_error(400, "invalid_request");
        };
        match self.0.fake.staged_refresh(token) {
            Some(Ok(mut claims)) => {
                claims.remove("nonce");
                ResponseTemplate::new(200).set_body_json(self.0.issue(claims, None))
            }
            Some(Err(StagedError::Transient)) => ResponseTemplate::new(503),
            Some(Err(_)) | None => oauth_error(400, "invalid_grant"),
        }
    }
}

impl Respond for Token {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let mut params = form(&req.body);
        let basic = basic_auth(req);
        let token_request = TokenRequest {
            grant_type: params.remove("grant_type").unwrap_or_default(),
            code: params.remove("code"),
            code_verifier: params.remove("code_verifier"),
            redirect_uri: params.remove("redirect_uri"),
            refresh_token: params.remove("refresh_token"),
            client_id: params
                .remove("client_id")
                .or_else(|| basic.as_ref().map(|(id, _)| id.clone())),
            has_secret: params.contains_key("client_secret")
                || basic.as_ref().is_some_and(|(_, s)| *s),
        };
        self.0.bindings().last_token_request = Some(token_request.clone());
        if token_request
            .client_id
            .as_deref()
            .is_some_and(|id| id != self.0.fake.client_id())
        {
            return oauth_error(401, "invalid_client");
        }
        match token_request.grant_type.as_str() {
            "authorization_code" => self.authorization_code(&token_request),
            "refresh_token" => self.refresh(&token_request),
            _ => oauth_error(400, "unsupported_grant_type"),
        }
    }
}

/// The claims inside the bearer token the mock issued, if the request carries one.
pub(crate) fn bearer_claims(req: &Request) -> Option<Claims> {
    let bearer = req
        .headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        });
    bearer
        .and_then(|t| t.split('.').nth(1))
        .and_then(|p| URL_SAFE_NO_PAD.decode(p).ok())
        .and_then(|raw| serde_json::from_slice::<Claims>(&raw).ok())
}

/// 401 with `WWW-Authenticate`, the way every bearer-protected endpoint refuses.
pub(crate) fn unauthorized() -> ResponseTemplate {
    ResponseTemplate::new(401).insert_header("www-authenticate", "Bearer error=\"invalid_token\"")
}

struct UserInfo;

impl Respond for UserInfo {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        bearer_claims(req).map_or_else(unauthorized, |c| {
            ResponseTemplate::new(200).set_body_json(Value::Object(c))
        })
    }
}

struct Logout;

impl Respond for Logout {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        query(&req.url, "post_logout_redirect_uri").map_or_else(
            || ResponseTemplate::new(200).set_body_string("logged out"),
            |target| ResponseTemplate::new(302).insert_header("location", target.as_str()),
        )
    }
}
