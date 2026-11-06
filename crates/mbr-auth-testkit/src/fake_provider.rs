//! An in-process identity provider: stages every outcome, signs real JWTs with the fixture
//! keys and serves its own JWKS through `JwksFetch`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use mbr_auth_core::claims::map_identity;
use mbr_auth_core::{
    AuthError, Claims, ClaimsConfig, IdentityProvider, PendingLogin, RefreshError,
    VerifiedIdentity, ct_eq,
};
use mbr_auth_jwt::{JwksFetch, JwtError};
use mbr_testkit::Clock;
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::{Value, json};
use url::Url;

use crate::claims::unix;
use crate::keys::{TestKey, ec_test_key, rsa_alt_test_key, rsa_test_key};

/// Default `client_id` the fake expects.
pub const CLIENT_ID: &str = "test-client";
/// Default `redirect_uri` the fake sends the browser back to.
pub const REDIRECT_URI: &str = "http://localhost:3000/auth/callback";
/// Lifetime of tokens the fake issues.
pub const TOKEN_TTL: Duration = Duration::from_mins(5);

/// How a staged code or refresh token fails.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StagedError {
    /// The provider is down: `exchange` → `AuthError::Upstream`, `refresh` → `Transient`.
    Transient,
    /// The provider rejects the grant: `exchange` → `InvalidToken`, `refresh` → `Rejected`.
    Rejected,
    /// The identity does not pass the membership gate: `exchange` → `NotAMember`.
    NotAMember,
}

/// A deliberately broken token, for verifier tests (`contracts/verifiers.md`).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forgery {
    /// `alg: none`, no signature.
    AlgNone,
    /// HMAC-signed with the public key as the secret (key confusion).
    Hs256,
    /// Signed by a key the JWKS does not publish, under the published `kid`.
    WrongKey,
    /// Signed correctly under a `kid` the JWKS does not list.
    UnknownKid,
    /// `aud` names another client.
    WrongAud,
    /// `nonce` differs from the one the login started with.
    WrongNonce,
    /// `exp` two minutes in the past.
    Expired,
    /// `nbf` two minutes in the future.
    NbfFuture,
    /// `iss` names another issuer.
    WrongIssuer,
    /// Several audiences and no `azp`.
    MultiAudNoAzp,
    /// No `sub`.
    MissingSub,
}

struct SigningKey {
    kid: String,
    key: TestKey,
}

impl SigningKey {
    fn jwk(&self) -> Value {
        self.key.jwk_with_kid(&self.kid)
    }
}

struct Inner {
    /// Newest RSA key first, then the retiring one(s), then the EC key.
    rsa: Vec<SigningKey>,
    ec: SigningKey,
    generation: u32,
    codes: HashMap<String, Result<Claims, StagedError>>,
    refresh: HashMap<String, Result<Claims, StagedError>>,
    last_code_verifier: Option<String>,
    refresh_counter: u64,
}

struct Shared {
    issuer: Url,
    clock: Arc<dyn Clock>,
    claims_cfg: ClaimsConfig,
    client_id: String,
    redirect_uri: Url,
    end_session: bool,
    fetch_count: AtomicU64,
    inner: Mutex<Inner>,
}

/// The fake. Cheap to clone; clones share state.
#[derive(Clone)]
pub struct FakeProvider(Arc<Shared>);

impl std::fmt::Debug for FakeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeProvider")
            .field("issuer", &self.0.issuer.as_str())
            .field("client_id", &self.0.client_id)
            .finish_non_exhaustive()
    }
}

impl FakeProvider {
    /// A fake for `issuer` whose tokens are stamped from `clock`. Keys start as `rsa-1` (RS256)
    /// and `ec-1` (ES256).
    #[must_use]
    pub fn new(issuer: Url, clock: Arc<dyn Clock>) -> Self {
        Self(Arc::new(Shared {
            issuer,
            clock,
            claims_cfg: ClaimsConfig::generic(),
            client_id: CLIENT_ID.to_owned(),
            redirect_uri: Url::parse(REDIRECT_URI).unwrap_or_else(|e| unreachable!("{e}")),
            end_session: true,
            fetch_count: AtomicU64::new(0),
            inner: Mutex::new(Inner {
                rsa: vec![SigningKey {
                    kid: "rsa-1".to_owned(),
                    key: rsa_test_key(),
                }],
                ec: SigningKey {
                    kid: "ec-1".to_owned(),
                    key: ec_test_key(),
                },
                generation: 1,
                codes: HashMap::new(),
                refresh: HashMap::new(),
                last_code_verifier: None,
                refresh_counter: 0,
            }),
        }))
    }

    fn rebuild(self, f: impl FnOnce(&mut Shared)) -> Self {
        let mut shared = Arc::try_unwrap(self.0)
            .unwrap_or_else(|_| panic!("FakeProvider builders must run before the fake is cloned"));
        f(&mut shared);
        Self(Arc::new(shared))
    }

    /// Replace the role mapping (default [`ClaimsConfig::generic`]).
    #[must_use]
    pub fn with_claims_config(self, cfg: ClaimsConfig) -> Self {
        self.rebuild(|s| s.claims_cfg = cfg)
    }

    /// Whether `end_session` returns a logout URL (default `true`).
    #[must_use]
    pub fn with_end_session(self, enabled: bool) -> Self {
        self.rebuild(|s| s.end_session = enabled)
    }

    /// The client the fake expects (defaults [`CLIENT_ID`] / [`REDIRECT_URI`]).
    #[must_use]
    pub fn with_client(self, client_id: &str, redirect_uri: Url) -> Self {
        self.rebuild(|s| {
            client_id.clone_into(&mut s.client_id);
            s.redirect_uri = redirect_uri;
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The configured issuer.
    #[must_use]
    pub fn issuer_url(&self) -> &Url {
        &self.0.issuer
    }

    /// The role mapping adapters under test should be configured with.
    #[must_use]
    pub fn claims_config(&self) -> &ClaimsConfig {
        &self.0.claims_cfg
    }

    /// The expected `client_id`.
    #[must_use]
    pub fn client_id(&self) -> &str {
        &self.0.client_id
    }

    /// The expected `redirect_uri`.
    #[must_use]
    pub fn redirect_uri(&self) -> &Url {
        &self.0.redirect_uri
    }

    /// The clock tokens are stamped from.
    #[must_use]
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.0.clock
    }

    /// `<issuer>/jwks`.
    #[must_use]
    pub fn jwks_url(&self) -> Url {
        self.join("jwks")
    }

    fn join(&self, path: &str) -> Url {
        let mut base = self.0.issuer.clone();
        {
            let mut segs = base
                .path_segments_mut()
                .unwrap_or_else(|()| unreachable!("issuer is not cannot-be-a-base"));
            segs.pop_if_empty().push(path);
        }
        base
    }

    /// Stage `code` to succeed with `claims`.
    pub fn stage_code(&self, code: &str, claims: Claims) {
        self.lock().codes.insert(code.to_owned(), Ok(claims));
    }

    /// Stage `code` to fail.
    pub fn stage_error(&self, code: &str, error: StagedError) {
        self.lock().codes.insert(code.to_owned(), Err(error));
    }

    /// Stage a refresh token to fail (`NotAMember` behaves as `Rejected`).
    pub fn stage_refresh_error(&self, token: &str, error: StagedError) {
        self.lock().refresh.insert(token.to_owned(), Err(error));
    }

    /// Stage a refresh token to succeed with `claims`.
    pub fn stage_refresh(&self, token: &str, claims: Claims) {
        self.lock().refresh.insert(token.to_owned(), Ok(claims));
    }

    /// What `code` is staged to do, if anything.
    #[must_use]
    pub fn staged_code(&self, code: &str) -> Option<Result<Claims, StagedError>> {
        self.lock().codes.get(code).cloned()
    }

    /// What a refresh token is staged to do, if anything.
    #[must_use]
    pub fn staged_refresh(&self, token: &str) -> Option<Result<Claims, StagedError>> {
        self.lock().refresh.get(token).cloned()
    }

    /// Mint a fresh refresh token that refreshes to `claims` (what the fake's own `exchange`
    /// hands out; the wiremock issuer uses it from the token endpoint).
    #[must_use]
    pub fn mint_refresh_token(&self, claims: Claims) -> String {
        let mut inner = self.lock();
        inner.refresh_counter += 1;
        let token = format!("refresh-{}", inner.refresh_counter);
        inner.refresh.insert(token.clone(), Ok(claims));
        token
    }

    /// Record the `code_verifier` a token request carried. The fake's own `exchange` does this;
    /// the wiremock issuer does it from the request body.
    pub fn record_code_verifier(&self, verifier: &str) {
        self.lock().last_code_verifier = Some(verifier.to_owned());
    }

    /// The last `code_verifier` seen.
    #[must_use]
    pub fn last_code_verifier(&self) -> Option<String> {
        self.lock().last_code_verifier.clone()
    }

    /// Publish a new RSA key `rsa-<n+1>` and sign with it. The previous key stays in the JWKS for
    /// one more rotation, then disappears.
    pub fn rotate_keys(&self) {
        let mut inner = self.lock();
        inner.generation += 1;
        let key = if inner.generation.is_multiple_of(2) {
            rsa_alt_test_key()
        } else {
            rsa_test_key()
        };
        let kid = format!("rsa-{}", inner.generation);
        inner.rsa.insert(0, SigningKey { kid, key });
        inner.rsa.truncate(2);
    }

    /// The current `kid` ID tokens are signed under.
    #[must_use]
    pub fn current_kid(&self) -> String {
        self.lock().rsa[0].kid.clone()
    }

    /// The JWKS document as currently published.
    #[must_use]
    pub fn jwks(&self) -> Value {
        let keys: Vec<Value> = {
            let inner = self.lock();
            let mut keys: Vec<Value> = inner.rsa.iter().map(SigningKey::jwk).collect();
            keys.push(inner.ec.jwk());
            keys
        };
        json!({ "keys": keys })
    }

    /// `OpenID` discovery document for this issuer.
    #[must_use]
    pub fn discovery(&self) -> Value {
        json!({
            "issuer": self.0.issuer.as_str().trim_end_matches('/'),
            "authorization_endpoint": self.join("authorize").as_str(),
            "token_endpoint": self.join("token").as_str(),
            "userinfo_endpoint": self.join("userinfo").as_str(),
            "jwks_uri": self.jwks_url().as_str(),
            "end_session_endpoint": self.0.end_session.then(|| self.join("logout").as_str().to_owned()),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256", "ES256"],
            "code_challenge_methods_supported": ["S256"],
            "scopes_supported": ["openid", "profile", "email", "offline_access"],
        })
    }

    /// How many times the JWKS was fetched through [`JwksFetch`] (and the wiremock issuer).
    #[must_use]
    pub fn fetch_count(&self) -> u64 {
        self.0.fetch_count.load(Ordering::SeqCst)
    }

    /// Count one JWKS fetch.
    pub fn record_fetch(&self) {
        self.0.fetch_count.fetch_add(1, Ordering::SeqCst);
    }

    /// Fill in `iss`, `aud`, `iat`, `exp` unless already present.
    fn complete(&self, mut claims: Claims) -> Claims {
        let now = self.0.clock.now();
        let iss = self.0.issuer.as_str().trim_end_matches('/').to_owned();
        claims.entry("iss").or_insert_with(|| json!(iss));
        claims
            .entry("aud")
            .or_insert_with(|| json!(self.0.client_id));
        claims.entry("iat").or_insert_with(|| json!(unix(now)));
        claims
            .entry("exp")
            .or_insert_with(|| json!(unix(now + TOKEN_TTL)));
        claims
    }

    fn sign_with(key: &SigningKey, typ: &str, claims: &Claims) -> SecretString {
        let mut header = Header::new(key.key.alg);
        header.kid = Some(key.kid.clone());
        header.typ = Some(typ.to_owned());
        let token = jsonwebtoken::encode(&header, claims, &key.key.encoding_key())
            .unwrap_or_else(|e| panic!("signing fixture token: {e}"));
        SecretString::from(token)
    }

    /// A signed ID token (`typ: JWT`) under the current RSA key.
    #[must_use]
    pub fn id_token(&self, claims: Claims) -> SecretString {
        let claims = self.complete(claims);
        let inner = self.lock();
        Self::sign_with(&inner.rsa[0], "JWT", &claims)
    }

    /// A signed access token (`typ: at+jwt`) under the current RSA key.
    #[must_use]
    pub fn access_token(&self, claims: Claims) -> SecretString {
        let claims = self.complete(claims);
        let inner = self.lock();
        Self::sign_with(&inner.rsa[0], "at+jwt", &claims)
    }

    /// A signed token under the EC key (`ec-1`).
    #[must_use]
    pub fn ec_token(&self, claims: Claims) -> SecretString {
        let claims = self.complete(claims);
        let inner = self.lock();
        Self::sign_with(&inner.ec, "JWT", &claims)
    }

    /// A token broken in exactly one way.
    ///
    /// # Panics
    /// When signing fails, which only happens with a corrupt key fixture.
    #[must_use]
    #[allow(
        clippy::significant_drop_tightening,
        reason = "the lock is held for the whole (short) signing step on purpose"
    )]
    pub fn forge(&self, claims: Claims, forgery: Forgery) -> SecretString {
        let now = self.0.clock.now();
        let mut claims = self.complete(claims);
        let inner = self.lock();
        let current = &inner.rsa[0];
        match forgery {
            Forgery::AlgNone => {
                let header = json!({ "alg": "none", "typ": "JWT", "kid": current.kid });
                let h = URL_SAFE_NO_PAD.encode(header.to_string());
                let p = URL_SAFE_NO_PAD.encode(Value::Object(claims).to_string());
                SecretString::from(format!("{h}.{p}."))
            }
            Forgery::Hs256 => {
                let mut header = Header::new(Algorithm::HS256);
                header.kid = Some(current.kid.clone());
                let secret = current.jwk().to_string();
                let token = jsonwebtoken::encode(
                    &header,
                    &claims,
                    &EncodingKey::from_secret(secret.as_bytes()),
                )
                .unwrap_or_else(|e| panic!("hs256 forgery: {e}"));
                SecretString::from(token)
            }
            Forgery::WrongKey => {
                let other = if current.key.kid() == rsa_test_key().kid() {
                    rsa_alt_test_key()
                } else {
                    rsa_test_key()
                };
                let key = SigningKey {
                    kid: current.kid.clone(),
                    key: other,
                };
                Self::sign_with(&key, "JWT", &claims)
            }
            Forgery::UnknownKid => {
                let key = SigningKey {
                    kid: "rsa-unknown".to_owned(),
                    key: if current.key.kid() == rsa_test_key().kid() {
                        rsa_test_key()
                    } else {
                        rsa_alt_test_key()
                    },
                };
                Self::sign_with(&key, "JWT", &claims)
            }
            Forgery::WrongAud => {
                claims.insert("aud".into(), json!("someone-else"));
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::WrongNonce => {
                claims.insert("nonce".into(), json!("not-the-nonce-you-sent"));
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::Expired => {
                claims.insert("exp".into(), json!(unix(now).saturating_sub(120)));
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::NbfFuture => {
                claims.insert("nbf".into(), json!(unix(now) + 120));
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::WrongIssuer => {
                claims.insert("iss".into(), json!("https://evil.example"));
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::MultiAudNoAzp => {
                claims.insert("aud".into(), json!([self.0.client_id, "another-client"]));
                claims.remove("azp");
                Self::sign_with(current, "JWT", &claims)
            }
            Forgery::MissingSub => {
                claims.remove("sub");
                Self::sign_with(current, "JWT", &claims)
            }
        }
    }

    /// Mint the three tokens and map the identity for `claims`.
    fn issue(&self, claims: Claims) -> Result<VerifiedIdentity, AuthError> {
        let claims = self.complete(claims);
        let issuer = self.0.issuer.as_str().trim_end_matches('/');
        let identity = map_identity(&claims, issuer, &self.0.claims_cfg)?;
        let now = self.0.clock.now();
        let refresh = self.mint_refresh_token(claims.clone());
        let mut access = claims.clone();
        access.remove("nonce");
        Ok(VerifiedIdentity {
            identity,
            id_token: Some(self.id_token(claims)),
            access_token: self.access_token(access),
            refresh_token: Some(SecretString::from(refresh)),
            expires_at: Some(now + TOKEN_TTL),
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("fake identity provider is down")]
struct Down;

#[allow(
    clippy::unused_async_trait_impl,
    reason = "staged answers are ready immediately; the trait is async"
)]
impl IdentityProvider for FakeProvider {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn issuer(&self) -> &str {
        self.0.issuer.as_str().trim_end_matches('/')
    }

    fn authorization_url(&self, pending: &PendingLogin) -> Url {
        let mut url = self.join("authorize");
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.0.client_id)
            .append_pair("redirect_uri", self.0.redirect_uri.as_str())
            .append_pair("scope", "openid profile email")
            .append_pair("state", &pending.state)
            .append_pair("nonce", &pending.nonce)
            .append_pair("code_challenge", pending.pkce_verifier.challenge().as_str())
            .append_pair("code_challenge_method", "S256");
        url
    }

    async fn exchange(
        &self,
        code: &str,
        pending: &PendingLogin,
    ) -> Result<VerifiedIdentity, AuthError> {
        let span = tracing::info_span!(
            "auth.exchange",
            auth.provider = "fake",
            auth.issuer = %self.issuer()
        );
        let _enter = span.enter();
        self.record_code_verifier(pending.pkce_verifier.expose());
        let staged = self.lock().codes.get(code).cloned();
        let claims = match staged {
            None | Some(Err(StagedError::Rejected)) => {
                tracing::debug!(target: "mbr_auth", "code rejected");
                return Err(AuthError::InvalidToken("invalid_grant".to_owned()));
            }
            Some(Err(StagedError::Transient)) => return Err(AuthError::Upstream(Box::new(Down))),
            Some(Err(StagedError::NotAMember)) => return Err(AuthError::NotAMember),
            Some(Ok(claims)) => claims,
        };
        let mut claims = claims;
        match claims.get("nonce").and_then(Value::as_str) {
            Some(nonce) if !ct_eq(nonce, &pending.nonce) => {
                return Err(AuthError::InvalidToken("nonce mismatch".to_owned()));
            }
            Some(_) => {}
            None => {
                claims.insert("nonce".into(), json!(pending.nonce));
            }
        }
        self.issue(claims)
    }

    async fn refresh(&self, token: &SecretString) -> Result<VerifiedIdentity, RefreshError> {
        let staged = self.lock().refresh.get(token.expose_secret()).cloned();
        match staged {
            Some(Ok(claims)) => self.issue(claims).map_err(|e| match e {
                AuthError::Upstream(src) => RefreshError::Transient(src),
                _ => RefreshError::Rejected,
            }),
            Some(Err(StagedError::Transient)) => Err(RefreshError::transient(Down)),
            Some(Err(_)) | None => Err(RefreshError::Rejected),
        }
    }

    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url> {
        if !self.0.end_session {
            return None;
        }
        let mut url = self.join("logout");
        {
            let mut q = url.query_pairs_mut();
            if let Some(id) = &verified.id_token {
                q.append_pair("id_token_hint", id.expose_secret());
            }
            q.append_pair("post_logout_redirect_uri", post_logout_redirect.as_str());
        }
        Some(url)
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the JWKS document is in memory; the trait is async"
)]
impl JwksFetch for FakeProvider {
    async fn fetch(&self, _url: &Url) -> Result<Vec<u8>, JwtError> {
        self.record_fetch();
        serde_json::to_vec(&self.jwks()).map_err(JwtError::jwks_unavailable)
    }
}
