//! `AuthState`: everything the extractors, layers and routes share, built once at startup.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mbr_auth_core::{
    AuthError, ChallengeStore, CsrfConfig, DynIdentityProvider, IdentityProvider,
    MembershipMapping, SessionManager, SessionPolicy, SessionStore, SharedChallengeStore,
    SharedProvider, SharedSessionStore, SharedUserDirectory, UserDirectory,
};
use mbr_testkit::{Clock, OsRandom, RandomSource, SystemClock};
use url::Url;

use crate::bearer::{ApiKeyResolver, SharedApiKeyResolver};
use crate::cookie::{CookieConfig, SameSite};
use crate::registry::ProviderRegistry;
#[cfg(feature = "passkeys")]
use mbr_auth_core::{
    InvitationStore, Invitations, PasskeyStore, RecoveryCodeStore, SharedInvitationStore,
};
#[cfg(feature = "passkeys")]
use mbr_auth_passkeys::{Ceremonies, PasskeyConfig, SharedCredentialStore};

/// Where the routes are mounted and where logout lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutePaths {
    /// Path the router returned by [`crate::routes`] is nested under. Default `/auth`.
    pub prefix: String,
    /// Same-origin path (or absolute URL) to send the browser to after logout. Default `/`.
    pub post_logout_redirect: String,
    /// Include raw provider claims in `GET /auth/me`. Default `false` (claims may carry PII).
    pub expose_claims: bool,
}

impl Default for RoutePaths {
    fn default() -> Self {
        Self {
            prefix: "/auth".to_owned(),
            post_logout_redirect: "/".to_owned(),
            expose_claims: false,
        }
    }
}

impl RoutePaths {
    /// Routes nested under `prefix`.
    #[must_use]
    pub fn new(prefix: &str) -> Self {
        Self {
            prefix: prefix.trim_end_matches('/').to_owned(),
            ..Self::default()
        }
    }

    /// Set the post-logout redirect.
    #[must_use]
    pub fn post_logout_redirect(mut self, target: &str) -> Self {
        target.clone_into(&mut self.post_logout_redirect);
        self
    }

    /// Include raw claims in `/auth/me`.
    #[must_use]
    pub const fn expose_claims(mut self, yes: bool) -> Self {
        self.expose_claims = yes;
        self
    }

    /// `<prefix>/login`: the `loginUrl` hint on 401 bodies when a provider is configured.
    #[must_use]
    pub fn login_url(&self) -> String {
        format!("{}/login", self.prefix)
    }

    /// `<prefix>/passkeys/login/start`: the `loginUrl` hint for passkey-only deployments.
    #[must_use]
    pub fn passkey_login_url(&self) -> String {
        format!("{}/passkeys/login/start", self.prefix)
    }
}

struct Sweeper(Mutex<Option<tokio::task::AbortHandle>>);

impl Drop for Sweeper {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.0.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
    }
}

/// Shared authentication state. Cheap to clone; every clone shares the stores and the sweeper.
#[derive(Clone)]
pub struct AuthState {
    /// The browser login providers, keyed by registry id.
    pub providers: ProviderRegistry,
    /// Session lifecycle.
    pub sessions: Arc<SessionManager<SharedSessionStore>>,
    /// Known users.
    pub users: SharedUserDirectory,
    /// Pending logins and ceremonies.
    pub challenges: SharedChallengeStore,
    /// Cookie names and attributes.
    pub cookies: CookieConfig,
    /// CSRF decision inputs.
    pub csrf: CsrfConfig,
    /// Mount points.
    pub routes: RoutePaths,
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// Randomness for state, nonce and PKCE.
    pub rng: Arc<dyn RandomSource>,
    /// API-key lookup for `Credential` and `PrincipalLayer`, when `.api_keys(..)` was configured.
    pub api_keys: Option<SharedApiKeyResolver>,
    /// How [`crate::AuthedUser`] maps bearer-token claims to memberships. Maps nothing unless
    /// `.bearer_memberships(..)` was configured.
    pub bearer_memberships: Arc<MembershipMapping>,
    /// Passkey ceremonies, when `.passkeys(..)` was configured.
    #[cfg(feature = "passkeys")]
    pub passkeys: Option<Arc<Ceremonies>>,
    /// Invitations, when `.invitations(..)` was configured. Who may issue one is up to the
    /// service: check the caller before calling [`Invitations::issue`].
    #[cfg(feature = "passkeys")]
    pub invitations: Option<Invitations>,
    sweeper: Arc<Sweeper>,
}

impl std::fmt::Debug for AuthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthState")
            .field("providers", &self.providers)
            .field("cookies", &self.cookies)
            .field("csrf", &self.csrf)
            .field("routes", &self.routes)
            .field("passkeys", &self.has_passkeys())
            .field("api_keys", &self.api_keys.is_some())
            .finish_non_exhaustive()
    }
}

impl AuthState {
    /// Start building for a service at `public_origin`.
    pub fn builder(public_origin: Url) -> AuthStateBuilder {
        AuthStateBuilder {
            public_origin,
            providers: Vec::new(),
            stores: None,
            policy: SessionPolicy::default(),
            cookie_name: "session".to_owned(),
            same_site: SameSite::Lax,
            require_csrf_token: false,
            routes: RoutePaths::default(),
            clock: None,
            rng: None,
            api_keys: None,
            bearer_memberships: MembershipMapping::none(),
            passkeys_declared: false,
            #[cfg(feature = "passkeys")]
            passkeys: None,
            #[cfg(feature = "passkeys")]
            passkey_store: None,
            #[cfg(feature = "passkeys")]
            invitation_store: None,
        }
    }

    /// Whether passkey ceremonies are configured.
    #[must_use]
    pub const fn has_passkeys(&self) -> bool {
        #[cfg(feature = "passkeys")]
        {
            self.passkeys.is_some()
        }
        #[cfg(not(feature = "passkeys"))]
        {
            false
        }
    }

    /// The `loginUrl` hint for 401 bodies: `<prefix>/login` when a browser provider is
    /// configured, `<prefix>/passkeys/login/start` for passkey-only deployments.
    #[must_use]
    pub fn login_url(&self) -> String {
        if self.providers.is_empty() && self.has_passkeys() {
            self.routes.passkey_login_url()
        } else {
            self.routes.login_url()
        }
    }

    /// The CSRF layer for this state.
    #[must_use]
    pub fn csrf_layer(&self) -> crate::CsrfLayer {
        crate::CsrfLayer::new(self.clone())
    }

    /// The principal layer for this state.
    #[must_use]
    pub fn principal_layer(&self) -> crate::PrincipalLayer {
        crate::PrincipalLayer::new(self.clone())
    }

    /// The session policy.
    #[must_use]
    pub fn policy(&self) -> &SessionPolicy {
        self.sessions.policy()
    }

    /// The absolute post-logout URL: `routes.post_logout_redirect` resolved against the origin.
    #[must_use]
    pub fn post_logout_url(&self) -> Url {
        self.cookies
            .public_origin
            .join(&self.routes.post_logout_redirect)
            .unwrap_or_else(|_| self.cookies.public_origin.clone())
    }

    /// Invalidate every session of `user` without deleting them. Returns the new epoch.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn bump_authz_epoch(&self, user: &mbr_auth_core::UserId) -> Result<u64, AuthError> {
        self.sessions.bump_authz_epoch(user).await
    }

    /// Remove a user and everything that lets them in: passkeys, recovery codes, an open
    /// invitation and every session. Returns whether the directory knew them.
    ///
    /// Sessions end last, so a failure can be retried until it succeeds.
    ///
    /// # Errors
    /// [`AuthError::Store`] on store failure.
    pub async fn remove_user(&self, user: &mbr_auth_core::UserId) -> Result<bool, AuthError> {
        let existed = self.users.remove(user).await?;
        // The directory drops only what its own store holds.
        #[cfg(feature = "passkeys")]
        if let Some(invitations) = &self.invitations {
            invitations.withdraw(user).await?;
        }
        #[cfg(feature = "passkeys")]
        if let Some(passkeys) = &self.passkeys {
            passkeys.forget(user).await?;
        }
        self.sessions
            .end_all(user, mbr_auth_core::EndReason::Revoked)
            .await?;
        Ok(existed)
    }

    /// Subscribe to session lifecycle events (issued, ended, epoch bumped).
    #[must_use]
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<mbr_auth_core::SessionEvent> {
        self.sessions.subscribe()
    }

    /// Stop the background sweeper. Dropping the last clone does the same.
    pub fn shutdown(&self) {
        if let Ok(mut guard) = self.sweeper.0.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
    }
}

struct Stores {
    sessions: SharedSessionStore,
    users: SharedUserDirectory,
    challenges: SharedChallengeStore,
}

/// Builds an [`AuthState`]. See [`AuthState::builder`].
#[must_use = "call `.finish()` to build the state"]
pub struct AuthStateBuilder {
    public_origin: Url,
    providers: Vec<(String, SharedProvider)>,
    stores: Option<Stores>,
    policy: SessionPolicy,
    cookie_name: String,
    same_site: SameSite,
    require_csrf_token: bool,
    routes: RoutePaths,
    clock: Option<Arc<dyn Clock>>,
    rng: Option<Arc<dyn RandomSource>>,
    api_keys: Option<SharedApiKeyResolver>,
    bearer_memberships: MembershipMapping,
    passkeys_declared: bool,
    #[cfg(feature = "passkeys")]
    passkeys: Option<PasskeyConfig>,
    #[cfg(feature = "passkeys")]
    passkey_store: Option<SharedCredentialStore>,
    #[cfg(feature = "passkeys")]
    invitation_store: Option<SharedInvitationStore>,
}

impl AuthStateBuilder {
    /// Register a browser login provider under its own `name()`.
    pub fn provider(self, provider: impl IdentityProvider) -> Self {
        self.shared_provider(Arc::new(provider) as Arc<dyn DynIdentityProvider>)
    }

    /// Register an already shared provider under its own `name()`.
    pub fn shared_provider(self, provider: SharedProvider) -> Self {
        let id = provider.name().to_owned();
        self.provider_as(id, provider)
    }

    /// Register `provider` under registry id `id` (`^[a-z][a-z0-9-]{0,31}$`), e.g. two OIDC
    /// issuers as `keycloak` and `entra`. The id is checked in [`Self::finish`].
    pub fn provider_as(mut self, id: impl Into<String>, provider: SharedProvider) -> Self {
        self.providers.push((id.into(), provider));
        self
    }

    /// Register every provider an `#[auth_providers]` declaration loaded, under its declared
    /// id. When the declaration includes `passkeys` and `.passkeys(..)` was not called, the
    /// passkey routes are enabled with [`mbr_auth_passkeys::PasskeyConfig`] defaults for the
    /// public origin (checked in [`Self::finish`]).
    #[cfg(feature = "providers")]
    pub fn providers(mut self, loaded: mbr_auth_providers::LoadedProviders) -> Self {
        self.passkeys_declared |= loaded.passkeys;
        self.providers.extend(
            loaded
                .providers
                .into_iter()
                .filter_map(|p| p.provider.map(|provider| (p.spec.id.to_owned(), provider))),
        );
        self
    }

    /// Map verified bearer-token claims to memberships for [`crate::AuthedUser`], e.g.
    /// [`MembershipMapping::keycloak`] for Keycloak access tokens.
    pub fn bearer_memberships(mut self, mapping: MembershipMapping) -> Self {
        self.bearer_memberships = mapping;
        self
    }

    /// Accept `Authorization: Bearer <api key>` through `resolver` (see
    /// [`crate::Credential`]).
    pub fn api_keys(mut self, resolver: impl ApiKeyResolver) -> Self {
        self.api_keys = Some(Arc::new(resolver));
        self
    }

    /// One store implementing every port (sessions, users, challenges).
    pub fn store<S>(mut self, store: S) -> Self
    where
        S: SessionStore + UserDirectory + ChallengeStore,
    {
        let store = Arc::new(store);
        self.stores = Some(Stores {
            sessions: SharedSessionStore::from(Arc::clone(&store)),
            users: SharedUserDirectory::from(Arc::clone(&store)),
            challenges: SharedChallengeStore::from(store),
        });
        self
    }

    /// Separate stores per port.
    pub fn stores(
        mut self,
        sessions: SharedSessionStore,
        users: SharedUserDirectory,
        challenges: SharedChallengeStore,
    ) -> Self {
        self.stores = Some(Stores {
            sessions,
            users,
            challenges,
        });
        self
    }

    /// One store implementing every port, passkeys and recovery codes included.
    #[cfg(feature = "passkeys")]
    pub fn store_with_passkeys<S>(mut self, store: S) -> Self
    where
        S: SessionStore + UserDirectory + ChallengeStore + PasskeyStore + RecoveryCodeStore,
    {
        let store = Arc::new(store);
        self.passkey_store = Some(SharedCredentialStore::from(Arc::clone(&store)));
        self.stores = Some(Stores {
            sessions: SharedSessionStore::from(Arc::clone(&store)),
            users: SharedUserDirectory::from(Arc::clone(&store)),
            challenges: SharedChallengeStore::from(store),
        });
        self
    }

    /// A separate passkey + recovery-code store (when `.stores(..)` splits the ports).
    #[cfg(feature = "passkeys")]
    pub fn passkey_store(mut self, store: SharedCredentialStore) -> Self {
        self.passkey_store = Some(store);
        self
    }

    /// Enable invitations and `POST <prefix>/invitations/redeem`. Needs `.passkeys(..)`. Pass
    /// a clone of the store the users are in: redeeming adds the user there.
    #[cfg(feature = "passkeys")]
    pub fn invitations<S: InvitationStore>(mut self, store: S) -> Self {
        self.invitation_store = Some(SharedInvitationStore::new(store));
        self
    }

    /// Enable the passkey routes. Needs a credential store: `.store_with_passkeys(..)`,
    /// `.in_memory()` or `.passkey_store(..)`.
    #[cfg(feature = "passkeys")]
    pub fn passkeys(mut self, config: PasskeyConfig) -> Self {
        self.passkeys = Some(config);
        self
    }

    /// `MemoryAuthStore`: for tests and single-replica services.
    pub fn in_memory(self) -> Self {
        #[cfg(feature = "passkeys")]
        {
            self.store_with_passkeys(mbr_auth_core::MemoryAuthStore::new())
        }
        #[cfg(not(feature = "passkeys"))]
        {
            self.store(mbr_auth_core::MemoryAuthStore::new())
        }
    }

    /// Session lifetimes and limits (default: 8h absolute, 30m idle, 10 per user).
    pub const fn policy(mut self, policy: SessionPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Cookie base name (default `session` → `__Host-session`).
    pub fn cookie_name(mut self, name: &str) -> Self {
        name.clone_into(&mut self.cookie_name);
        self
    }

    /// Session-cookie `SameSite` (default `Lax`).
    pub const fn same_site(mut self, same_site: SameSite) -> Self {
        self.same_site = same_site;
        self
    }

    /// Require `x-csrf-token` on every mutation, even same-origin ones.
    pub const fn require_csrf_token(mut self, yes: bool) -> Self {
        self.require_csrf_token = yes;
        self
    }

    /// Mount points and the post-logout redirect.
    pub fn routes(mut self, routes: RoutePaths) -> Self {
        self.routes = routes;
        self
    }

    /// The clock (default: the system clock).
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// The random source (default: the OS RNG).
    pub fn rng(mut self, rng: Arc<dyn RandomSource>) -> Self {
        self.rng = Some(rng);
        self
    }

    /// Validate and build. Starts the sweeper (sessions, challenges and invitations
    /// every `policy.sweep_interval`) when called inside a tokio runtime.
    ///
    /// # Errors
    /// [`AuthError::Config`] when no store is configured, neither a provider nor passkeys are
    /// configured, passkeys are configured without a credential store, invitations without
    /// passkeys, the origin is plain `http://` off loopback, the cookie name is invalid, or the
    /// post-logout redirect does not resolve against the origin.
    pub fn finish(self) -> Result<AuthState, AuthError> {
        let Some(stores) = self.stores else {
            return Err(AuthError::Config(
                "AuthState needs a store: call `.store(..)` or `.in_memory()`".to_owned(),
            ));
        };
        #[cfg(feature = "passkeys")]
        let passkey_config =
            passkey_config(self.passkeys, self.passkeys_declared, &self.public_origin)?;
        #[cfg(feature = "passkeys")]
        let passkey_login = passkey_config.is_some();
        #[cfg(not(feature = "passkeys"))]
        let passkey_login = passkey_config(self.passkeys_declared)?;
        #[cfg(feature = "passkeys")]
        if self.invitation_store.is_some() && !passkey_login {
            return Err(AuthError::Config(
                "invitations need passkeys: call `.passkeys(..)`".to_owned(),
            ));
        }
        let providers = ProviderRegistry::new(self.providers)?;
        if providers.is_empty() && !passkey_login {
            return Err(AuthError::Config(
                "AuthState needs a way to log in: call `.provider(..)` or `.passkeys(..)`"
                    .to_owned(),
            ));
        }
        let cookies = CookieConfig::from_public_origin(&self.cookie_name, &self.public_origin)?
            .same_site(self.same_site);
        if self
            .public_origin
            .join(&self.routes.post_logout_redirect)
            .is_err()
        {
            return Err(AuthError::Config(format!(
                "post_logout_redirect {:?} is not a valid path or URL",
                self.routes.post_logout_redirect
            )));
        }
        if self.policy.sweep_interval.is_zero() {
            return Err(AuthError::Config(
                "SessionPolicy::sweep_interval must be positive".to_owned(),
            ));
        }
        let clock = self.clock.unwrap_or_else(|| Arc::new(SystemClock));
        let rng = self.rng.unwrap_or_else(|| Arc::new(OsRandom));
        let sessions = Arc::new(SessionManager::new(
            stores.sessions,
            self.policy,
            Arc::clone(&clock),
            Arc::clone(&rng),
        ));
        #[cfg(feature = "passkeys")]
        let invitations = self
            .invitation_store
            .map(|store| Invitations::new(store, Arc::clone(&clock), Arc::clone(&rng)));
        let sweeper = spawn_sweeper(
            Arc::clone(&sessions),
            stores.challenges.clone(),
            Arc::clone(&clock),
            #[cfg(feature = "passkeys")]
            invitations.clone(),
        );
        #[cfg(feature = "passkeys")]
        let passkeys = match passkey_config {
            None => None,
            Some(cfg) => {
                let Some(store) = self.passkey_store else {
                    return Err(AuthError::Config(
                        "passkeys need a credential store: call `.store_with_passkeys(..)`, \
                         `.in_memory()` or `.passkey_store(..)`"
                            .to_owned(),
                    ));
                };
                Some(Arc::new(Ceremonies::with_stores(
                    cfg,
                    store,
                    stores.challenges.clone(),
                    stores.users.clone(),
                    Arc::clone(&clock),
                    Arc::clone(&rng),
                )))
            }
        };
        Ok(AuthState {
            providers,
            sessions,
            users: stores.users,
            challenges: stores.challenges,
            csrf: CsrfConfig::from_public_origin(self.public_origin)
                .require_token(self.require_csrf_token),
            cookies,
            routes: self.routes,
            clock,
            rng,
            api_keys: self.api_keys,
            bearer_memberships: Arc::new(self.bearer_memberships),
            #[cfg(feature = "passkeys")]
            passkeys,
            #[cfg(feature = "passkeys")]
            invitations,
            sweeper: Arc::new(sweeper),
        })
    }
}

/// Sweep sessions, challenges and invitations on the policy's interval. Without a runtime,
/// nothing runs and the caller is expected to call `sweep_once`/`sweep` itself.
fn spawn_sweeper(
    sessions: Arc<SessionManager<SharedSessionStore>>,
    challenges: SharedChallengeStore,
    clock: Arc<dyn Clock>,
    #[cfg(feature = "passkeys")] invitations: Option<Invitations>,
) -> Sweeper {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::debug!(target: "mbr_auth", "no tokio runtime at AuthState::finish; sweeper not started");
        return Sweeper(Mutex::new(None));
    };
    let interval: Duration = sessions.policy().sweep_interval;
    let task = handle.spawn(async move {
        let mut tick = tokio::time::interval(interval);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await;
        loop {
            tick.tick().await;
            if let Err(e) = sessions.sweep_once().await {
                tracing::warn!(target: "mbr_auth", error = %e, "session sweep failed");
            }
            if let Err(e) = challenges.sweep(clock.now()).await {
                tracing::warn!(target: "mbr_auth", error = %e, "challenge sweep failed");
            }
            #[cfg(feature = "passkeys")]
            if let Some(invitations) = &invitations
                && let Err(e) = invitations.sweep().await
            {
                tracing::warn!(target: "mbr_auth", error = %e, "invitation sweep failed");
            }
        }
    });
    Sweeper(Mutex::new(Some(task.abort_handle())))
}

/// The passkey configuration to use: the explicit one, else defaults for the origin when a
/// provider declaration includes `passkeys`.
#[cfg(feature = "passkeys")]
fn passkey_config(
    explicit: Option<PasskeyConfig>,
    declared: bool,
    origin: &Url,
) -> Result<Option<PasskeyConfig>, AuthError> {
    match explicit {
        Some(cfg) => Ok(Some(cfg)),
        None if declared => PasskeyConfig::builder(origin.clone())
            .finish()
            .map(Some)
            .map_err(|e| AuthError::Config(format!("passkeys: {e}"))),
        None => Ok(None),
    }
}

/// Without the `passkeys` feature a declaration that includes passkeys cannot be served.
#[cfg(not(feature = "passkeys"))]
fn passkey_config(declared: bool) -> Result<bool, AuthError> {
    if declared {
        return Err(AuthError::Config(
            "the provider declaration includes passkeys but the `passkeys` feature of \
             mbr-auth-axum is off"
                .to_owned(),
        ));
    }
    Ok(false)
}
