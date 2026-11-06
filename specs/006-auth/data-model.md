# Data Model: Authentication and Session Crates

All types are `#![forbid(unsafe_code)]`, edition 2024. Secrets are `secrecy::SecretString` / `SecretBox<T>`; every `Debug` impl on a type holding one is hand-written to print `[REDACTED]`. Traits use native `async fn` (RPITIT) with `Send` futures; each has a `dyn`-compatible counterpart only where the Axum state holds `Arc<dyn ...>` (noted). `Clock` and `RandomSource` are 003's `mbr_testkit` traits, re-exported by `mbr-auth-core`.

## 1. `mbr-auth-core`

### 1.1 Identity

```rust
pub struct UserId(String);                      // "<issuer>#<subject>"; Display, FromStr, Hash, Eq, serde
impl UserId { pub fn new(issuer: &str, subject: &str) -> Self; pub fn as_str(&self) -> &str; }

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role { Owner, Admin, User }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub subject: String,
    pub issuer: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub roles: BTreeSet<Role>,
    pub claims: serde_json::Map<String, serde_json::Value>, // raw, provider-specific
}
impl Identity { pub fn user_id(&self) -> UserId; pub fn has_role(&self, Role) -> bool; }

pub struct VerifiedIdentity {
    pub identity: Identity,
    pub id_token: Option<SecretString>,
    pub access_token: SecretString,
    pub refresh_token: Option<SecretString>,
    pub expires_at: Option<SystemTime>,
}
// Debug: identity shown, tokens "[REDACTED]"
```

### 1.2 Identity provider port

```rust
pub struct PendingLogin {
    pub state: String,            // >= 32 random bytes, base64url
    pub nonce: String,            // >= 32 random bytes, base64url
    pub pkce_verifier: pkce::Verifier,
    pub return_to: String,        // already passed through csrf::safe_return_path
    pub created_at: SystemTime,
}
impl PendingLogin {
    pub fn new(rng: &dyn RandomSource, clock: &dyn Clock, return_to: &str) -> Self; // only constructor
    pub fn is_expired(&self, now: SystemTime, ttl: Duration) -> bool;              // ttl default 10 min
}

#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    #[error("identity provider temporarily unavailable")] Transient(#[source] Box<dyn Error + Send + Sync>),
    #[error("refresh token rejected")]                    Rejected,
}

pub trait IdentityProvider: Send + Sync + 'static {
    fn name(&self) -> &'static str;                                        // "oidc" | "github" | "discord" | "fake"
    fn issuer(&self) -> &str;
    fn authorization_url(&self, pending: &PendingLogin) -> Url;
    fn exchange(&self, code: &str, pending: &PendingLogin)
        -> impl Future<Output = Result<VerifiedIdentity, AuthError>> + Send;
    fn refresh(&self, token: &SecretString)
        -> impl Future<Output = Result<VerifiedIdentity, RefreshError>> + Send;
    fn end_session(&self, verified: &VerifiedIdentity, post_logout_redirect: &Url) -> Option<Url>;
}
pub trait DynIdentityProvider: Send + Sync { /* boxed-future mirror */ }
impl<T: IdentityProvider> DynIdentityProvider for T {}
pub type SharedProvider = Arc<dyn DynIdentityProvider>;
```

### 1.3 PKCE, tokens, constant time

```rust
pub mod pkce {
    pub struct Verifier(SecretString);              // 43 chars base64url(32 bytes)
    pub struct Challenge(String);                   // base64url(SHA-256(verifier))
    impl Verifier { pub fn new(rng: &dyn RandomSource) -> Self; pub fn challenge(&self) -> Challenge; pub fn expose(&self) -> &str; }
    pub const METHOD: &str = "S256";
}
pub mod token {
    pub fn random_token(rng: &dyn RandomSource) -> SecretString;        // 32 bytes base64url
    #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct TokenHash(String);                                         // 64 lowercase hex
    pub fn token_hash(token: &SecretString) -> TokenHash;
    impl TokenHash { pub fn as_str(&self) -> &str; pub fn csrf_token(&self) -> String; } // hex(SHA-256("mbr-auth-csrf-v1" || hash))
}
pub fn ct_eq(a: impl AsRef<[u8]>, b: impl AsRef<[u8]>) -> bool;         // subtle::ConstantTimeEq; false on length mismatch
```

### 1.4 Claims mapping

```rust
pub struct RoleMapping {
    pub claim: String,                 // dotted path, e.g. "realm_access.roles" or "resource_access[\"keel\"].roles"
    pub owner: Vec<String>,
    pub admin: Vec<String>,
    pub user: Vec<String>,             // empty = everyone who passes `required` is User
    pub required: Vec<String>,         // any-of; empty = no gate
}
pub struct ClaimsConfig {
    pub subject: String,               // default "sub"
    pub email: String,                 // default "email"
    pub name: String,                  // default "name"; fallback "preferred_username"
    pub roles: RoleMapping,
}
impl ClaimsConfig {
    pub fn generic() -> Self;                               // roles claim "roles"
    pub fn keycloak() -> Self;                              // "realm_access.roles"
    pub fn keycloak_client(client_id: &str) -> Self;        // "resource_access[\"<id>\"].roles"
}
pub type Claims = serde_json::Map<String, serde_json::Value>;
pub fn lookup<'a>(claims: &'a Claims, path: &str) -> Option<&'a serde_json::Value>;
pub fn map_identity(claims: &Claims, issuer: &str, cfg: &ClaimsConfig) -> Result<Identity, AuthError>; // Err(NotAMember) when `required` unmet
```

### 1.5 CSRF (HTTP-type free)

```rust
pub struct RequestParts<'a> {               // built by mbr-auth-axum from HeaderMap; constructible in tests
    pub origin: Option<&'a str>,
    pub sec_fetch_site: Option<&'a str>,
    pub csrf_token: Option<&'a str>,        // x-csrf-token header
}
pub struct CsrfConfig { pub public_origin: Url, pub require_token: bool /* default false */ }
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum CsrfError { OriginMismatch, CrossSite, MissingToken, TokenMismatch }
pub fn check_mutation(parts: &RequestParts, session_csrf: &str, cfg: &CsrfConfig) -> Result<(), CsrfError>;
pub fn safe_return_path(input: &str) -> String;   // "/" unless input is a same-origin absolute path (starts with "/", not "//", no "\\", no scheme)
```

Rules for `check_mutation`: `Origin` present and equal to `public_origin` (scheme+host+port) → ok unless `Sec-Fetch-Site` is present and not `same-origin`/`none`; `Origin` absent → require `x-csrf-token` matching under `ct_eq`; `Sec-Fetch-Site: cross-site` → `CrossSite` regardless; `require_token = true` adds the token check to every mutation.

### 1.6 Sessions

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionScope { Full, CredentialManagement }

pub struct Session {
    pub token_hash: TokenHash,
    pub user_id: UserId,
    pub identity: Identity,
    pub provider: String,
    pub scope: SessionScope,
    pub created_at: SystemTime,
    pub last_seen: SystemTime,
    pub expires_at: SystemTime,          // created_at + policy.absolute (manager-computed)
    pub idle_expires_at: SystemTime,     // last_seen + policy.idle (manager-computed)
    pub authz_epoch: u64,
    pub refresh_token: Option<SecretString>,
}
impl Session { pub fn csrf_token(&self) -> String; }   // delegates to token_hash

pub struct SessionPolicy {
    pub absolute: Duration,          // 8h
    pub idle: Duration,              // 30m
    pub max_sessions_per_user: u32,  // 10
    pub sweep_interval: Duration,    // 5m
    pub touch_granularity: Duration, // 60s
    pub recovery_scope_lifetime: Duration, // 15m (absolute and idle for CredentialManagement sessions)
}
impl Default for SessionPolicy {}

pub trait SessionStore: Send + Sync + 'static {
    fn insert(&self, session: &Session) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn find(&self, hash: &TokenHash) -> impl Future<Output = Result<Option<Session>, StoreError>> + Send;
    fn touch(&self, hash: &TokenHash, now: SystemTime, idle_until: SystemTime) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn remove(&self, hash: &TokenHash) -> impl Future<Output = Result<Option<Session>, StoreError>> + Send;
    fn remove_for_user(&self, user: &UserId) -> impl Future<Output = Result<Vec<Session>, StoreError>> + Send;
    fn sessions_for_user(&self, user: &UserId) -> impl Future<Output = Result<Vec<Session>, StoreError>> + Send; // oldest first
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, StoreError>> + Send;
    fn authz_epoch(&self, user: &UserId) -> impl Future<Output = Result<u64, StoreError>> + Send;      // 0 when unknown
    fn bump_authz_epoch(&self, user: &UserId) -> impl Future<Output = Result<u64, StoreError>> + Send; // returns new epoch
}
pub trait DynSessionStore { /* boxed mirror */ }
/// Newtype (not an alias): `Arc<dyn DynSessionStore>` wrapped so it can implement `SessionStore`
/// again without the "not general enough" lifetime error inside `async` extractor futures.
#[derive(Clone)] pub struct SharedSessionStore(Arc<dyn DynSessionStore>);   // ::new(store) / ::from_arc / From<Arc<S>>
#[derive(Clone)] pub struct SharedUserDirectory(Arc<dyn DynUserDirectory>);  // same shape; implements UserDirectory
#[derive(Clone)] pub struct SharedChallengeStore(Arc<dyn DynChallengeStore>); // same shape; implements ChallengeStore

pub trait UserDirectory: Send + Sync + 'static {
    fn upsert(&self, identity: &Identity) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn find(&self, user: &UserId) -> impl Future<Output = Result<Option<Identity>, StoreError>> + Send;
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum EndReason { Logout, AbsoluteExpiry, IdleExpiry, EpochBumped, Evicted, Revoked, Swept }
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum SessionEvent { Issued { user_id: UserId, scope: SessionScope }, Ended { user_id: UserId, reason: EndReason } }

pub struct SessionManager<S: SessionStore> { /* store, policy, clock, rng, events: broadcast::Sender<SessionEvent> */ }
impl<S: SessionStore> SessionManager<S> {
    pub fn new(store: S, policy: SessionPolicy, clock: Arc<dyn Clock>, rng: Arc<dyn RandomSource>) -> Self;
    pub async fn issue(&self, verified: VerifiedIdentity, provider: &str, scope: SessionScope) -> Result<(SecretString, Session), AuthError>; // evicts oldest beyond cap
    pub async fn resolve(&self, token: &SecretString) -> Result<Option<Session>, AuthError>;   // find + expiry/epoch checks + throttled touch
    pub async fn end(&self, hash: &TokenHash, reason: EndReason) -> Result<(), AuthError>;
    pub async fn end_all(&self, user: &UserId, reason: EndReason) -> Result<u32, AuthError>;
    pub async fn rotate(&self, hash: &TokenHash) -> Result<(SecretString, Session), AuthError>;
    pub async fn bump_authz_epoch(&self, user: &UserId) -> Result<u64, AuthError>;
    pub async fn sweep_once(&self) -> Result<u64, AuthError>;
    pub fn sweeper(self: Arc<Self>) -> impl Future<Output = ()> + Send;   // loops every policy.sweep_interval using tokio::time (consumer spawns)
    pub fn subscribe(&self) -> broadcast::Receiver<SessionEvent>;
}
```

### 1.7 Challenges (pending logins and WebAuthn ceremonies)

```rust
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeKind { OidcLogin, PasskeyRegister, PasskeyLogin }

pub struct Challenge {
    pub id: String,                       // state (OIDC) or random challenge id; base64url
    pub kind: ChallengeKind,
    pub user_id: Option<UserId>,
    pub payload: serde_json::Value,       // PendingLogin (OIDC) or serialized webauthn-rs state; opaque to stores
    pub created_at: SystemTime,
    pub expires_at: SystemTime,
}
pub trait ChallengeStore: Send + Sync + 'static {
    fn insert(&self, c: &Challenge) -> impl Future<Output = Result<(), StoreError>> + Send;      // Err(Conflict) on duplicate id
    fn take(&self, id: &str, kind: ChallengeKind, now: SystemTime) -> impl Future<Output = Result<Option<Challenge>, StoreError>> + Send; // atomic read+delete; expired → None (and deleted)
    fn sweep(&self, now: SystemTime) -> impl Future<Output = Result<u64, StoreError>> + Send;
}
```

### 1.8 Passkey records (traits in core, ceremonies in `mbr-auth-passkeys`)

```rust
pub struct CredentialId(Vec<u8>);          // Display/serde as base64url
pub struct PasskeyCredential {
    pub credential_id: CredentialId,
    pub user_id: UserId,
    pub nickname: String,
    pub public_key: serde_json::Value,     // serialized webauthn_rs Passkey
    pub sign_count: u32,
    pub counter_supported: bool,           // false when the authenticator reported 0 at registration and every assertion
    pub transports: Vec<String>,
    pub backup_eligible: bool,
    pub backup_state: bool,
    pub aaguid: Option<uuid::Uuid>,
    pub created_at: SystemTime,
    pub last_used_at: Option<SystemTime>,
    pub cloned_at: Option<SystemTime>,     // set by flag_cloned; credential refuses logins while set
}
pub trait PasskeyStore: Send + Sync + 'static {
    fn insert_credential(&self, c: &PasskeyCredential) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn credentials_for_user(&self, user: &UserId) -> impl Future<Output = Result<Vec<PasskeyCredential>, StoreError>> + Send;
    fn find_by_credential_id(&self, id: &CredentialId) -> impl Future<Output = Result<Option<PasskeyCredential>, StoreError>> + Send;
    fn update_sign_count(&self, id: &CredentialId, sign_count: u32, backup_state: bool, used_at: SystemTime) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn flag_cloned(&self, id: &CredentialId, at: SystemTime) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn delete(&self, user: &UserId, id: &CredentialId) -> impl Future<Output = Result<bool, StoreError>> + Send;
    fn rename(&self, user: &UserId, id: &CredentialId, nickname: &str) -> impl Future<Output = Result<bool, StoreError>> + Send;
}
pub struct RecoveryCode(SecretString);     // display form "XXXXXXXX-XXXXXXXX"
pub struct RecoveryCodes;
impl RecoveryCodes {
    pub const COUNT: usize = 10;
    pub fn generate(rng: &dyn RandomSource) -> Vec<RecoveryCode>;
    pub fn normalise(input: &str) -> Result<String, AuthError>;   // uppercase, strip '-', O→0, I/L→1; Err(InvalidRecoveryCode) on bad length/alphabet
    pub fn hash(code: &str) -> TokenHash;
}
pub trait RecoveryCodeStore: Send + Sync + 'static {
    fn replace_all(&self, user: &UserId, hashes: &[TokenHash], now: SystemTime) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn consume(&self, hash: &TokenHash, now: SystemTime) -> impl Future<Output = Result<Option<UserId>, StoreError>> + Send; // None if unknown/used
    fn unused_count(&self, user: &UserId) -> impl Future<Output = Result<u32, StoreError>> + Send;
}
```

Memory implementations in core (feature `mem`, default on): `MemorySessionStore`, `MemoryUserDirectory`, `MemoryChallengeStore`, `MemoryPasskeyStore`, `MemoryRecoveryCodeStore`, and `MemoryAuthStore` implementing all five (what `AuthState::in_memory()` uses). All are `Clone` over `Arc<Mutex<..>>`.

### 1.9 Core errors

```rust
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("store unavailable")]     Unavailable(#[source] Box<dyn Error + Send + Sync>),
    #[error("conflict")]              Conflict,
    #[error("serialization failed")]  Serialization(#[source] Box<dyn Error + Send + Sync>),
}

#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    Unauthenticated,                       // "unauthenticated"           401
    Forbidden,                             // "forbidden"                 403
    InsufficientScope,                     // "insufficient_scope"        403
    InvalidState,                          // "invalid_state"             400
    NotAMember,                            // "not_a_member"              403
    CsrfRejected(#[source] CsrfError),     // "csrf_rejected"             403
    InvalidToken(String),                  // "invalid_token"             401 (reason logged, not returned)
    InvalidCredential,                     // "invalid_credential"        401
    CredentialCloned,                      // "credential_cloned"         403
    UserVerificationRequired,              // "user_verification_required" 403
    LastCredential,                        // "last_credential"           409
    InvalidRecoveryCode,                   // "invalid_recovery_code"     401
    UnknownUser,                           // "unknown_user"              403
    Upstream(#[source] Box<dyn Error + Send + Sync>),   // "upstream_unavailable" 502
    Store(#[from] StoreError),             // "internal"                  500 (logged, hidden)
    Config(String),                        // "invalid_config"            startup only, exit 2 via 002 StartError
}
impl AuthError { pub fn code(&self) -> &'static str; pub fn status(&self) -> u16; }
impl From<AuthError> for mbr_errors::ApiError { /* code(), status(), message = code's fixed text; Store/Upstream carry cause */ }
pub type Result<T, E = AuthError> = core::result::Result<T, E>;
```

Stable browser-facing codes (FR-031): `unauthenticated`, `forbidden`, `invalid_state`, `not_a_member`, `csrf_rejected`; passkey additions: `credential_cloned`, `last_credential`, `invalid_credential`, `invalid_recovery_code`, `user_verification_required`, `insufficient_scope`.

## 2. `mbr-auth-jwt`

```rust
pub const ALLOWED_ALGS: &[Algorithm] = &[RS256, RS384, RS512, ES256, ES384, PS256, PS384, PS512];

pub trait JwksFetch: Send + Sync + 'static {
    fn fetch(&self, url: &Url) -> impl Future<Output = Result<Vec<u8>, JwtError>> + Send;  // body bytes, caller caps at 1 MiB
}
pub struct ReqwestFetch(reqwest::Client);   // feature `reqwest`, default on

pub struct JwksCacheConfig { pub soft_age: Duration /*15m*/, pub fruitless_fetch_every: Duration /*60s*/, pub max_body: usize /*1 MiB*/, pub timeout: Duration /*10s*/ }
pub struct JwksCache<F: JwksFetch> { /* url, fetcher, clock, RwLock<State{ keys: Vec<Jwk>, fetched_at, last_miss_fetch_at }> */ }
impl<F: JwksFetch> JwksCache<F> {
    pub fn new(jwks_url: Url, fetch: F, clock: Arc<dyn Clock>, cfg: JwksCacheConfig) -> Self;
    pub async fn key_for(&self, kid: Option<&str>, alg: Algorithm) -> Result<SelectedKey, JwtError>;   // refresh rules in contracts/verifiers.md
    pub async fn refresh(&self) -> Result<(), JwtError>;
    pub fn stats(&self) -> JwksStats { fetches: u64, last_fetch: Option<SystemTime>, key_count: usize };
}
pub struct SelectedKey { pub kid: Option<String>, pub alg: Algorithm, pub decoding: DecodingKey }

pub struct IdTokenVerifier<F: JwksFetch> { /* issuer, client_id, jwks, leeway, clock */ }
pub struct IdTokenConfig { pub issuer: Url, pub client_id: String, pub leeway: Duration /*60s, max 300s*/ }
impl<F: JwksFetch> IdTokenVerifier<F> {
    pub fn new(cfg: IdTokenConfig, jwks: Arc<JwksCache<F>>, clock: Arc<dyn Clock>) -> Self;
    pub async fn verify(&self, id_token: &SecretString, expected_nonce: &str) -> Result<Claims, JwtError>;
}

pub struct AccessTokenVerifier<F: JwksFetch> { /* issuer, resource (aud), required_scopes, resource_metadata_url, jwks, leeway, clock */ }
pub struct AccessTokenConfig { pub issuer: Url, pub resource: Url, pub resource_metadata: Url, pub required_scopes: Vec<String>, pub leeway: Duration }
impl<F: JwksFetch> AccessTokenVerifier<F> {
    pub async fn verify(&self, bearer: &SecretString) -> Result<AccessClaims, JwtError>;
    pub fn challenge(&self, failure: Option<&JwtError>) -> String;  // WWW-Authenticate value
}
pub struct AccessClaims { pub subject: String, pub scopes: BTreeSet<String>, pub client_id: Option<String>, pub expires_at: SystemTime, pub raw: Claims }

pub mod sign { pub fn rs256(claims: &impl Serialize, key_pem: &SecretBox<Vec<u8>>, kid: Option<&str>) -> Result<SecretString, JwtError>; } // used by mbr-github-app and testkit

#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum JwtError {
    Missing,                                   // "unauthenticated"   401 (no token)
    Invalid(&'static str),                     // "invalid_token"     401; reason: "alg_not_allowed" | "unknown_kid" | "signature" | "expired" | "not_yet_valid" | "issuer" | "audience" | "azp" | "nonce" | "missing_claim" | "malformed"
    Forbidden(&'static str),                   // "forbidden"         403; "insufficient_scope"
    JwksUnavailable(#[source] Box<dyn Error + Send + Sync>),   // "upstream_unavailable" 502
    Config(String),
}
impl JwtError { pub fn code(&self) -> &'static str; }
impl From<JwtError> for AuthError; impl From<JwtError> for ApiError;
```

## 3. `mbr-auth-oidc`

```rust
pub struct OidcConfig {
    pub issuer: Url, pub client_id: String, pub client_secret: Option<SecretString>,
    pub redirect_url: Url,                         // PUBLIC_ORIGIN + "/auth/callback" by default
    pub scopes: Vec<String>,                       // default ["openid","profile","email"]
    pub ca_file: Option<PathBuf>,
    pub claims: ClaimsConfig,                      // default ClaimsConfig::keycloak()
    pub endpoints: Endpoints,                      // Discover | Manual { authorization, token, jwks, end_session: Option, userinfo: Option }
    pub silent_reauth: bool,                       // prompt=none support (default false)
    pub origin_locked: bool,                       // feature `origin-locked`; default true when feature enabled
    pub leeway: Duration,
}
impl OidcConfig { pub fn from_env(lookup: &impl mbr_config::Lookup, public_origin: &Url) -> Result<Self, AuthError>; pub fn builder(issuer: Url, client_id: impl Into<String>) -> OidcConfigBuilder; }
// env: OIDC_ISSUER, OIDC_CLIENT_ID, OIDC_CLIENT_SECRET(_FILE), OIDC_SCOPES, OIDC_CA_FILE, OIDC_AUTHORIZATION_URL, OIDC_TOKEN_URL, OIDC_JWKS_URL, OIDC_END_SESSION_URL, OIDC_USERINFO_URL, OIDC_CLAIMS_PRESET (keycloak|generic), OIDC_ROLES_CLAIM, OIDC_ROLE_OWNER/ADMIN/USER/REQUIRED (comma lists)
pub struct OidcProvider { /* openidconnect CoreClient or ManualClient, IdTokenVerifier, http client, metadata (end_session_endpoint) */ }
impl OidcProvider { pub async fn discover(cfg: OidcConfig, clock: Arc<dyn Clock>) -> Result<Self, AuthError>; }  // fails with Config on non-https non-loopback issuer
impl IdentityProvider for OidcProvider {}
pub struct OriginLockedClient { /* feature origin-locked */ }
#[non_exhaustive] pub enum OidcError { Discovery(..), Exchange(..), Verify(#[from] JwtError), Config(String) }  // code(): "upstream_unavailable" | "invalid_token" | "invalid_config"
```

## 4. `mbr-auth-oauth`

```rust
pub struct GitHubConfig { pub client_id: String, pub client_secret: SecretString, pub redirect_url: Url, pub api_url: Url /* https://api.github.com */, pub claims: ClaimsConfig, pub allowed_orgs: Vec<String> /* optional gate */ }
pub struct DiscordConfig { pub client_id: String, pub client_secret: SecretString, pub redirect_url: Url, pub required_guild: Option<String>, pub claims: ClaimsConfig }
pub struct GitHub(..); pub struct Discord(..);   // impl IdentityProvider; refresh: GitHub → Rejected (no refresh tokens), Discord → real refresh
// identity.issuer = "https://github.com" | "https://discord.com"; subject = numeric id as string; claims = user JSON (+ "guilds": [ids] for Discord)
#[non_exhaustive] pub enum OAuthError { Exchange(..), Profile(..), NotAMember, Config(String) }
```

## 5. `mbr-auth-axum`

```rust
pub struct CookieConfig { pub name: String /* "session" → "__Host-session" */, pub public_origin: Url, pub same_site: SameSite /* Lax */, pub secure: bool, pub host_prefix: bool }
impl CookieConfig {
    pub fn from_public_origin(name: &str, origin: &Url) -> Self;     // secure/host_prefix = origin is https or not loopback
    pub fn session_cookie_name(&self) -> String;                     // "__Host-<name>" or "<name>" on loopback http
    pub fn csrf_cookie_name(&self) -> String;                        // "<session name>-csrf"
    pub fn set_session(&self, token: &SecretString, max_age: Duration) -> HeaderValue;   // HttpOnly; Secure; SameSite=<cfg>; Path=/
    pub fn set_csrf(&self, csrf: &str, max_age: Duration) -> HeaderValue;               // Secure; SameSite=Strict; Path=/ (not HttpOnly)
    pub fn clear_session(&self) -> HeaderValue; pub fn clear_csrf(&self) -> HeaderValue;  // Max-Age=0
}
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str>;   // first match wins

#[derive(Clone)]
pub struct AuthState {
    pub provider: Option<SharedProvider>,
    pub sessions: Arc<SessionManager<SharedSessionStore>>,
    pub users: Arc<dyn DynUserDirectory>,
    pub challenges: Arc<dyn DynChallengeStore>,
    pub passkeys: Option<Arc<PasskeyCeremonies>>,     // feature passkeys
    pub cookies: CookieConfig,
    pub csrf: CsrfConfig,
    pub routes: RoutePaths { prefix: "/auth", login, callback, logout, me, post_logout_redirect: "/" },
    pub clock: Arc<dyn Clock>, pub rng: Arc<dyn RandomSource>,
}
impl AuthState { pub fn builder(public_origin: Url) -> AuthStateBuilder; }
// AuthStateBuilder: .provider(impl IdentityProvider) .store(impl SessionStore + UserDirectory + ChallengeStore [+ PasskeyStore + RecoveryCodeStore]) .in_memory() .policy(SessionPolicy) .cookie_name(&str) .same_site(SameSite) .passkeys(PasskeyConfig) .clock(..) .rng(..) .finish() -> Result<AuthState, AuthError>
// finish() validates: provider or passkeys present; origin http ⇒ loopback; rp_id suffix rule.

pub struct SessionUser(pub Arc<Session>);        // FromRequestParts<S: FromRef<AuthState>>; requires scope Full; 401 {"error":"unauthenticated","code":"unauthenticated","loginUrl":"/auth/login"}; 403 insufficient_scope for CredentialManagement
pub struct ManagementUser(pub Arc<Session>);     // any scope
pub struct OptionalUser(pub Option<Arc<Session>>);
#[non_exhaustive] pub enum Credential { Session(Arc<Session>), ApiKey(ApiKeyId) }  // FromRequestParts; Bearer wins; 401 / 502
pub trait ApiKeyResolver: Send + Sync { fn resolve(&self, key: &SecretString) -> impl Future<Output = Result<Option<ApiKeyId>, AuthError>> + Send; }
pub struct ApiKeyId(pub String);
#[non_exhaustive] pub enum Principal { Session(Identity), ApiKey(ApiKeyId), Anonymous }
#[derive(Clone)] pub struct CurrentPrincipal(pub Arc<Principal>);  // request extension

pub struct CsrfLayer(AuthState);       // safe methods pass; else session (401) + check_mutation (403); inserts SessionUser extension
pub struct PrincipalLayer(AuthState);  // never rejects; inserts CurrentPrincipal
pub fn routes(state: AuthState) -> Router<S>;   // see contracts/http-routes.md
pub mod tower_sessions { pub struct SessionStoreAdapter(SharedSessionStore); }  // feature tower-sessions
```

## 6. `mbr-auth-passkeys`

```rust
pub struct PasskeyConfig {
    pub rp_id: String,                     // default: PUBLIC_ORIGIN host
    pub rp_origin: Url,                    // PUBLIC_ORIGIN
    pub rp_name: String,
    pub challenge_ttl: Duration,           // 5m
    pub user_verification: UserVerificationPolicy, // Required
    pub resident_key: ResidentKeyRequirement,      // Preferred
    pub allow_subdomains: bool,            // false
}
impl PasskeyConfig { pub fn new(public_origin: &Url, rp_name: &str) -> Self; pub fn rp_id(self, id: &str) -> Self; pub fn danger_user_verification_preferred(self) -> Self; pub fn validate(&self) -> Result<(), AuthError>; }

pub struct Ceremonies<P: PasskeyStore, C: ChallengeStore, R: RecoveryCodeStore> { /* webauthn, stores, clock, rng */ }
impl Ceremonies {
    pub async fn register_start(&self, identity: &Identity, nickname: &str) -> Result<(ChallengeId, CreationChallengeResponse), AuthError>;
    pub async fn register_finish(&self, user: &UserId, challenge_id: &str, cred: RegisterPublicKeyCredential, nickname: &str) -> Result<RegistrationOutcome, AuthError>;
    pub async fn login_start(&self) -> Result<(ChallengeId, RequestChallengeResponse), AuthError>;   // discoverable; no user hint
    pub async fn login_finish(&self, challenge_id: &str, cred: PublicKeyCredential) -> Result<PasskeyCredential, AuthError>;  // counter + UV checks, store updates
    pub async fn list(&self, user: &UserId) -> Result<Vec<PasskeyCredential>, AuthError>;
    pub async fn delete(&self, user: &UserId, id: &CredentialId) -> Result<(), AuthError>;   // LastCredential unless unused recovery codes > 0
    pub async fn rename(&self, user: &UserId, id: &CredentialId, nickname: &str) -> Result<(), AuthError>;
    pub async fn regenerate_recovery_codes(&self, user: &UserId) -> Result<Vec<RecoveryCode>, AuthError>;
    pub async fn consume_recovery_code(&self, code: &str) -> Result<UserId, AuthError>;
}
pub struct RegistrationOutcome { pub credential: PasskeyCredential, pub recovery_codes: Option<Vec<RecoveryCode>> /* Some on the user's first credential */ }
#[non_exhaustive] pub enum PasskeyError { Webauthn(#[source] WebauthnError), Store(#[from] StoreError), Config(String) }  // maps to AuthError::{InvalidCredential, CredentialCloned, UserVerificationRequired, InvalidState, ...}
```

## 7. `mbr-auth-webhooks`

```rust
#[non_exhaustive] pub enum Scheme { GitHubSha256, ForgejoGitea, GenericHeader(HeaderName) }
pub struct Secrets { pub current: SecretString, pub previous: Option<(SecretString, SystemTime /* valid_until */)> }
pub fn verify(scheme: &Scheme, headers: &HeaderMap, body: &[u8], secrets: &Secrets, now: SystemTime) -> Result<(), WebhookError>;
pub fn delivery_id(scheme: &Scheme, headers: &HeaderMap) -> Option<&str>;
pub trait DeliveryDedupe: Send + Sync { fn seen(&self, id: &str, now: SystemTime) -> impl Future<Output = Result<bool, WebhookError>> + Send; }  // true = duplicate
pub struct MemoryDedupe { /* LRU capacity 10_000, ttl 24h */ }
#[non_exhaustive] pub enum WebhookError { MissingSignature, MalformedSignature, SignatureMismatch, Duplicate, Store(..) }  // codes: "missing_signature" 401, "malformed_signature" 400, "signature_mismatch" 401, "duplicate_delivery" 202
```

## 8. `mbr-github-app`

```rust
pub struct GitHubAppConfig { pub app_id: u64, pub private_key: SecretBox<Vec<u8>>, pub installation_id: Option<u64>, pub api_url: Url }
impl GitHubAppConfig { pub fn from_env(lookup: &impl Lookup) -> Result<Self, GitHubAppError>; }   // GITHUB_APP_ID, GITHUB_APP_PRIVATE_KEY(_FILE), GITHUB_APP_INSTALLATION_ID, GITHUB_API_URL
pub struct AppJwt;  impl AppJwt { pub fn mint(cfg: &GitHubAppConfig, clock: &dyn Clock) -> Result<SecretString, GitHubAppError>; }  // iat=now-60, exp=now+540, iss=app_id
pub struct InstallationTokens { /* client, cfg, clock, Mutex<HashMap<u64, (SecretString, SystemTime)>> */ }
impl InstallationTokens { pub async fn token(&self, installation_id: u64) -> Result<SecretString, GitHubAppError>; pub async fn token_for_owner(&self, owner: &str) -> Result<SecretString, GitHubAppError>; pub async fn installation_for_owner(&self, owner: &str) -> Result<u64, GitHubAppError>; }
#[non_exhaustive] pub enum GitHubAppError { Key(..), Api { status: u16 }, Upstream(..), Config(String) }
```

## 9. `mbr-k8s-auth`

```rust
pub struct TokenCell { /* path, interval, Mutex<(SecretString, Instant)>, clock */ }
impl TokenCell { pub fn new(path: PathBuf, interval: Duration, clock: Arc<dyn Clock>) -> Result<Self, K8sAuthError>; pub fn projected(clock: Arc<dyn Clock>) -> Result<Self, K8sAuthError>; pub fn get(&self) -> Result<SecretString, K8sAuthError>; }
pub struct ServiceAccountToken(TokenCell);
pub struct ImpersonationConfig { pub group_prefix: String /* "mbr:" */, pub api_key_user: Option<String> }
pub struct ImpersonationLayer(ImpersonationConfig);   // tower Layer; reads CurrentPrincipal extension; fails closed
pub fn get_secret_key(path: &Path) -> Result<SecretBox<[u8; 32]>, K8sAuthError>;
#[non_exhaustive] pub enum K8sAuthError { NoPrincipal, Io { path: PathBuf, source: io::Error }, InsecurePermissions { path: PathBuf, mode: u32 }, WrongLength { expected: usize, actual: usize } }  // codes: "forbidden" 403 for NoPrincipal; others startup
```

## 10. `mbr-auth-testkit`

```rust
pub struct FakeProvider { /* issuer url, keys (RSA + EC), staged codes, staged errors, claims builder */ }
impl FakeProvider {
    pub fn new(issuer: Url, clock: Arc<dyn Clock>) -> Self;
    pub fn stage_code(&self, code: &str, claims: ClaimsBuilder) -> &Self;
    pub fn stage_error(&self, code: &str, err: StagedError) -> &Self;    // Transient | Rejected | NotAMember
    pub fn rotate_keys(&self);
    pub fn jwks(&self) -> serde_json::Value;
    pub fn id_token(&self, claims: ClaimsBuilder, nonce: &str) -> SecretString;
    pub fn access_token(&self, claims: ClaimsBuilder) -> SecretString;
    pub fn forge(&self, claims: ClaimsBuilder, kind: Forgery) -> SecretString;   // AlgNone | Hs256 | WrongKey | UnknownKid | WrongAud | WrongNonce | Expired | NbfFuture | WrongIssuer
}
impl IdentityProvider for FakeProvider {}
impl JwksFetch for FakeProvider {}  // serves its own JWKS without network, counts fetches
pub struct ClaimsBuilder;  // .sub() .email() .name() .roles(path, [..]) .aud() .exp() .nbf() .scope() .extra(key, value)
pub mod keys { pub fn rsa_test_key() -> (SecretBox<Vec<u8>>, serde_json::Value /* jwk */); pub fn ec_test_key(); }  // fixed PEMs under test_keys/
pub mod wiremock_issuer { pub async fn start(fake: &FakeProvider) -> MockIssuer { base_url, discovery, jwks, token, authorize, end_session, fetch_count() } }
pub struct SoftAuthenticator;   // feature passkeys; see research R14
pub struct SessionJar;          // cookie-jar helper for mbr-testkit-http oneshot flows: login(), csrf(), headers()
// macros: provider_conformance!, session_store_conformance!, passkey_store_conformance! (contracts/testkit.md)
```

## 11. SQL schema

### 11.1 PostgreSQL (`crates/mbr-auth-store-postgres/migrations/`)

`0001_auth_sessions.sql`:
```sql
CREATE TABLE IF NOT EXISTS auth_users (
    user_id     TEXT PRIMARY KEY,
    identity    JSONB NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL
);
CREATE TABLE IF NOT EXISTS auth_user_epochs (
    user_id     TEXT PRIMARY KEY,
    authz_epoch BIGINT NOT NULL DEFAULT 0,
    updated_at  TIMESTAMPTZ NOT NULL
);
CREATE TABLE IF NOT EXISTS auth_sessions (
    token_hash      TEXT PRIMARY KEY CHECK (char_length(token_hash) = 64),
    user_id         TEXT NOT NULL,
    identity        JSONB NOT NULL,
    provider        TEXT NOT NULL,
    scope           TEXT NOT NULL DEFAULT 'full' CHECK (scope IN ('full', 'credential_management')),
    created_at      TIMESTAMPTZ NOT NULL,
    last_seen       TIMESTAMPTZ NOT NULL,
    expires_at      TIMESTAMPTZ NOT NULL,
    idle_expires_at TIMESTAMPTZ NOT NULL,
    authz_epoch     BIGINT NOT NULL,
    refresh_token   TEXT
);
CREATE INDEX IF NOT EXISTS auth_sessions_user_created_idx ON auth_sessions (user_id, created_at);
CREATE INDEX IF NOT EXISTS auth_sessions_expiry_idx ON auth_sessions (LEAST(expires_at, idle_expires_at));
CREATE TABLE IF NOT EXISTS auth_challenges (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL CHECK (kind IN ('oidc_login', 'passkey_register', 'passkey_login')),
    user_id     TEXT,
    payload     JSONB NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL,
    expires_at  TIMESTAMPTZ NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_challenges_expires_idx ON auth_challenges (expires_at);
```

`0002_auth_passkeys.sql`:
```sql
CREATE TABLE IF NOT EXISTS auth_passkeys (
    credential_id     BYTEA PRIMARY KEY,
    user_id           TEXT NOT NULL REFERENCES auth_users (user_id) ON DELETE CASCADE,
    nickname          TEXT NOT NULL DEFAULT '',
    public_key        JSONB NOT NULL,
    sign_count        BIGINT NOT NULL DEFAULT 0 CHECK (sign_count >= 0),
    counter_supported BOOLEAN NOT NULL DEFAULT TRUE,
    transports        TEXT[] NOT NULL DEFAULT '{}',
    backup_eligible   BOOLEAN NOT NULL DEFAULT FALSE,
    backup_state      BOOLEAN NOT NULL DEFAULT FALSE,
    aaguid            UUID,
    created_at        TIMESTAMPTZ NOT NULL,
    last_used_at      TIMESTAMPTZ,
    cloned_at         TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS auth_passkeys_user_idx ON auth_passkeys (user_id);
CREATE TABLE IF NOT EXISTS auth_recovery_codes (
    code_hash   TEXT PRIMARY KEY CHECK (char_length(code_hash) = 64),
    user_id     TEXT NOT NULL REFERENCES auth_users (user_id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL,
    used_at     TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS auth_recovery_codes_user_idx ON auth_recovery_codes (user_id);
```

`compat/fathom_keel_to_mbr.sql` (not embedded; applied by hand during US7): `ALTER TABLE <keel sessions> RENAME TO auth_sessions;` plus `ADD COLUMN IF NOT EXISTS provider/scope/expires_at/idle_expires_at` with backfill `expires_at = created_at + interval '8 hours'`, `idle_expires_at = last_seen + interval '30 minutes'`, and `INSERT INTO auth_users SELECT DISTINCT ON (user_id) ... FROM auth_sessions`. Exact keel column names are confirmed in T-task against fathom's migration directory.

### 11.2 SQLite (`crates/mbr-auth-store-sqlite/migrations/`)

Same files, same table and column names, with: `TIMESTAMPTZ → INTEGER` (unix milliseconds), `JSONB → TEXT` (JSON), `BYTEA → BLOB`, `TEXT[] → TEXT` (JSON array), `UUID → TEXT`, `BOOLEAN → INTEGER CHECK (x IN (0,1))`, `BIGINT → INTEGER`; `CREATE INDEX ... ON auth_sessions (MIN(expires_at, idle_expires_at))` replaces `LEAST`. `PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;` set on connect.

### 11.3 Key statements (both stores)

- `issue` (manager → store `insert`) in Postgres runs `SELECT authz_epoch FROM auth_user_epochs WHERE user_id = $1 FOR UPDATE` and the `INSERT` in one transaction (spec edge case); SQLite does the same inside `BEGIN IMMEDIATE`.
- `take` challenge: `DELETE FROM auth_challenges WHERE id = $1 AND kind = $2 RETURNING *` then compare `expires_at > now` in Rust (expired rows are returned as `None`, already deleted).
- `consume` recovery code: `UPDATE auth_recovery_codes SET used_at = $2 WHERE code_hash = $1 AND used_at IS NULL RETURNING user_id`.
- `sweep`: `DELETE FROM auth_sessions WHERE expires_at <= $1 OR idle_expires_at <= $1` and `DELETE FROM auth_challenges WHERE expires_at <= $1`.

## 12. State machines

### 12.1 Browser login (OIDC / OAuth)

```
Anonymous
  │ GET /auth/login?return_to=…        PendingLogin::new → ChallengeStore.insert(kind=OidcLogin, id=state, ttl 10m)
  ▼
PendingLogin(state)  ── 303 → IdP
  │ GET /auth/callback?code&state      ChallengeStore.take(state)
  ├─ None / expired ──────────────────────────────► 400 invalid_state            (nothing created)
  │ provider.exchange(code, pending)   (PKCE verifier, nonce compared ct_eq)
  ├─ Err(NotAMember) ─────────────────────────────► 403 not_a_member
  ├─ Err(Upstream) ───────────────────────────────► 502 upstream_unavailable
  ├─ Err(InvalidToken) ───────────────────────────► 401 invalid_token
  │ users.upsert(identity); sessions.issue(.., Full)  (evicts oldest beyond cap → Ended{Evicted})
  ▼
Active(session)  ── Set-Cookie session (Lax) + csrf (Strict); 303 return_to; SessionEvent::Issued
  │ each request: sessions.resolve(token)
  ├─ now ≥ expires_at ─────────────► Ended{AbsoluteExpiry}; cookie cleared on next auth route
  ├─ now ≥ idle_expires_at ────────► Ended{IdleExpiry}
  ├─ epoch ≠ store epoch ──────────► Ended{EpochBumped}
  ├─ else touch if last_seen older than granularity
  │ POST /auth/logout (CSRF checked)
  ▼
Ended{Logout}  ── clear cookies; 303 end_session_endpoint?id_token_hint… or post_logout_redirect
```

### 12.2 Passkey registration

```
Active(session, scope Full|CredentialManagement)
  │ POST /auth/passkeys/register/start {nickname}   webauthn.start_passkey_registration(exclude = user's credential ids)
  │                                                 ChallengeStore.insert(kind=PasskeyRegister, user_id, payload=PasskeyRegistration, ttl 5m)
  ▼
Registering(challengeId) ── 200 {challengeId, publicKey: CreationChallengeResponse}
  │ POST /auth/passkeys/register/finish {challengeId, credential}   ChallengeStore.take → None → 400 invalid_state
  │ webauthn.finish_passkey_registration
  ├─ Err ──────────────────────────────────────────► 400 invalid_credential
  ├─ !user_verified && policy Required ────────────► 403 user_verification_required
  │ PasskeyStore.insert_credential (counter_supported = sign_count > 0 at registration)
  │ first credential for user? → RecoveryCodes.generate → RecoveryCodeStore.replace_all
  ▼
Registered ── 201 {credential, recoveryCodes: [..] | null}
```

### 12.3 Passkey login

```
Anonymous
  │ POST /auth/passkeys/login/start {}            webauthn.start_discoverable_authentication
  │                                               ChallengeStore.insert(kind=PasskeyLogin, user_id=None, payload=DiscoverableAuthentication, ttl 5m)
  ▼
Asserting(challengeId) ── 200 {challengeId, publicKey: RequestChallengeResponse}
  │ POST /auth/passkeys/login/finish {challengeId, credential}
  │ ChallengeStore.take → None ───────────────────► 400 invalid_state
  │ PasskeyStore.find_by_credential_id(credential.rawId)
  ├─ None or cloned_at.is_some() ─────────────────► 401 invalid_credential
  │ webauthn.finish_discoverable_authentication(.., &[stored passkey])
  ├─ Err ──────────────────────────────────────────► 401 invalid_credential
  ├─ !user_verified && policy Required ────────────► 403 user_verification_required
  ├─ counter_supported && new_count <= stored ──────► flag_cloned; 403 credential_cloned
  │ update_sign_count(new_count, backup_state, now); users.find(user_id)
  ├─ None ─────────────────────────────────────────► 403 unknown_user
  │ sessions.issue(identity, provider="passkey", Full)
  ▼
Active(session) ── identical cookies and shape to 12.1
```

### 12.4 Recovery

```
Anonymous ── POST /auth/recovery {code}
  │ RecoveryCodes.normalise → hash → RecoveryCodeStore.consume(hash, now)
  ├─ None ─────────────────────────────────────────► 401 invalid_recovery_code
  │ users.find(user_id) → sessions.issue(identity, "recovery", CredentialManagement)   (15m absolute+idle)
  ▼
Active(CredentialManagement) ── may call /auth/passkeys/* and /auth/recovery/regenerate; every other SessionUser route → 403 insufficient_scope
```
