//! Registration and login ceremonies, credential management and recovery codes.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbr_auth_core::{
    AuthError, Challenge, ChallengeKind, ChallengeStore, CredentialId, Identity, PasskeyCredential,
    PasskeyStore, RecoveryCode, RecoveryCodeStore, RecoveryCodes, SharedChallengeStore,
    SharedUserDirectory, StoreError, TokenHash, UserDirectory, UserId,
};
use mbr_auth_passkeys_verify::{ApprovalRecord, ApprovalVerifier, SignedAssertion};
use mbr_testkit::{Clock, RandomSource, RandomSourceExt as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use webauthn_rs_core::WebauthnCore;
use webauthn_rs_core::error::WebauthnError;
use webauthn_rs_core::proto::{
    AttestationConveyancePreference, AuthenticationState, Credential, RegistrationState,
    UserVerificationPolicy,
};
use webauthn_rs_proto::{
    CreationChallengeResponse, Mediation, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

use crate::{PasskeyConfig, PasskeyError};

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>;

/// Object-safe union of [`PasskeyStore`] and [`RecoveryCodeStore`]; implemented for every
/// type that implements both.
pub trait CredentialStore: Send + Sync {
    /// See [`PasskeyStore::insert_credential`].
    fn insert_credential<'a>(&'a self, c: &'a PasskeyCredential) -> BoxFut<'a, ()>;
    /// See [`PasskeyStore::credentials_for_user`].
    fn credentials_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<PasskeyCredential>>;
    /// See [`PasskeyStore::find_by_credential_id`].
    fn find_by_credential_id<'a>(
        &'a self,
        id: &'a CredentialId,
    ) -> BoxFut<'a, Option<PasskeyCredential>>;
    /// See [`PasskeyStore::update_sign_count`].
    fn update_sign_count<'a>(
        &'a self,
        id: &'a CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> BoxFut<'a, ()>;
    /// See [`PasskeyStore::flag_cloned`].
    fn flag_cloned<'a>(&'a self, id: &'a CredentialId, at: SystemTime) -> BoxFut<'a, ()>;
    /// See [`PasskeyStore::delete`].
    fn delete<'a>(&'a self, user: &'a UserId, id: &'a CredentialId) -> BoxFut<'a, bool>;
    /// See [`PasskeyStore::rename`].
    fn rename<'a>(
        &'a self,
        user: &'a UserId,
        id: &'a CredentialId,
        nickname: &'a str,
    ) -> BoxFut<'a, bool>;
    /// See [`RecoveryCodeStore::replace_all`].
    fn replace_all<'a>(
        &'a self,
        user: &'a UserId,
        hashes: &'a [TokenHash],
        now: SystemTime,
    ) -> BoxFut<'a, ()>;
    /// See [`RecoveryCodeStore::consume`].
    fn consume<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> BoxFut<'a, Option<UserId>>;
    /// See [`RecoveryCodeStore::unused_count`].
    fn unused_count<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u32>;
}

impl<T: PasskeyStore + RecoveryCodeStore> CredentialStore for T {
    fn insert_credential<'a>(&'a self, c: &'a PasskeyCredential) -> BoxFut<'a, ()> {
        Box::pin(PasskeyStore::insert_credential(self, c))
    }
    fn credentials_for_user<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, Vec<PasskeyCredential>> {
        Box::pin(PasskeyStore::credentials_for_user(self, user))
    }
    fn find_by_credential_id<'a>(
        &'a self,
        id: &'a CredentialId,
    ) -> BoxFut<'a, Option<PasskeyCredential>> {
        Box::pin(PasskeyStore::find_by_credential_id(self, id))
    }
    fn update_sign_count<'a>(
        &'a self,
        id: &'a CredentialId,
        sign_count: u32,
        backup_state: bool,
        used_at: SystemTime,
    ) -> BoxFut<'a, ()> {
        Box::pin(PasskeyStore::update_sign_count(
            self,
            id,
            sign_count,
            backup_state,
            used_at,
        ))
    }
    fn flag_cloned<'a>(&'a self, id: &'a CredentialId, at: SystemTime) -> BoxFut<'a, ()> {
        Box::pin(PasskeyStore::flag_cloned(self, id, at))
    }
    fn delete<'a>(&'a self, user: &'a UserId, id: &'a CredentialId) -> BoxFut<'a, bool> {
        Box::pin(PasskeyStore::delete(self, user, id))
    }
    fn rename<'a>(
        &'a self,
        user: &'a UserId,
        id: &'a CredentialId,
        nickname: &'a str,
    ) -> BoxFut<'a, bool> {
        Box::pin(PasskeyStore::rename(self, user, id, nickname))
    }
    fn replace_all<'a>(
        &'a self,
        user: &'a UserId,
        hashes: &'a [TokenHash],
        now: SystemTime,
    ) -> BoxFut<'a, ()> {
        Box::pin(RecoveryCodeStore::replace_all(self, user, hashes, now))
    }
    fn consume<'a>(&'a self, hash: &'a TokenHash, now: SystemTime) -> BoxFut<'a, Option<UserId>> {
        Box::pin(RecoveryCodeStore::consume(self, hash, now))
    }
    fn unused_count<'a>(&'a self, user: &'a UserId) -> BoxFut<'a, u32> {
        Box::pin(RecoveryCodeStore::unused_count(self, user))
    }
}

/// A shared, type-erased [`CredentialStore`].
#[derive(Clone)]
pub struct SharedCredentialStore(Arc<dyn CredentialStore>);

impl SharedCredentialStore {
    /// Share `store`.
    pub fn new<S: CredentialStore + 'static>(store: S) -> Self {
        Self(Arc::new(store))
    }

    /// Wrap an already shared store.
    #[must_use]
    pub fn from_arc(store: Arc<dyn CredentialStore>) -> Self {
        Self(store)
    }
}

impl<S: CredentialStore + 'static> From<Arc<S>> for SharedCredentialStore {
    fn from(store: Arc<S>) -> Self {
        Self(store)
    }
}

impl std::ops::Deref for SharedCredentialStore {
    type Target = dyn CredentialStore;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}

impl fmt::Debug for SharedCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedCredentialStore")
    }
}

/// A registration challenge for the browser, plus the id the finish call must echo.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegistrationStart {
    /// Opaque; sent back with the attestation.
    pub challenge_id: String,
    /// `navigator.credentials.create` options.
    pub public_key: CreationChallengeResponse,
}

/// A stored credential and, for the user's first passkey, their recovery codes.
#[derive(Debug)]
pub struct RegistrationOutcome {
    /// What was stored.
    pub credential: PasskeyCredential,
    /// Shown exactly once; `None` unless this was the user's first passkey.
    pub recovery_codes: Option<Vec<RecoveryCode>>,
}

/// A login challenge for the browser.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoginStart {
    /// Opaque; sent back with the assertion.
    pub challenge_id: String,
    /// `navigator.credentials.get` options.
    pub public_key: RequestChallengeResponse,
}

/// A verified login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginOutcome {
    /// The user who signed in.
    pub identity: Identity,
    /// The credential used, after the counter update.
    pub credential: PasskeyCredential,
}

/// A user's passkeys and how many recovery codes they have left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// Oldest first.
    pub passkeys: Vec<PasskeyCredential>,
    /// Unused recovery codes.
    pub recovery_codes_remaining: u32,
}

#[derive(Serialize, Deserialize)]
struct RegisterPayload {
    state: RegistrationState,
}

#[derive(Serialize, Deserialize)]
struct LoginPayload {
    state: AuthenticationState,
}

/// A step-up approval challenge for the browser.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalStart {
    /// Opaque; sent back with the assertion.
    pub challenge_id: String,
    /// `navigator.credentials.get` options, limited to the user's own passkeys.
    pub public_key: RequestChallengeResponse,
    /// When the challenge stops being accepted.
    pub expires_at: SystemTime,
}

/// A verified approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalOutcome {
    /// What the caller bound to the challenge at start, returned unchanged so it can be
    /// compared with the request being approved.
    pub binding: serde_json::Value,
    /// The credential used, after the counter update.
    pub credential: PasskeyCredential,
}

/// A finished signed approval.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SignedApprovalOutcome {
    /// What was approved. `to_bytes()` is what the passkey signed.
    pub record: ApprovalRecord,
    /// The assertion as received, for another program to verify.
    pub assertion: SignedAssertion,
    /// The credential used, with its updated counter.
    pub credential: PasskeyCredential,
}

/// Whether the browser says the page was framed by another site. Client data that isn't JSON is
/// left for the library to refuse.
fn from_another_sites_frame(credential: &PublicKeyCredential) -> bool {
    serde_json::from_slice::<serde_json::Value>(&credential.response.client_data_json).is_ok_and(
        |data| {
            data.get("crossOrigin") == Some(&serde_json::Value::Bool(true))
                || data.get("topOrigin").is_some()
        },
    )
}

/// The payload key of a signed approval: the record's canonical bytes. [`ApprovalPayload`] never
/// has it, which keeps the two kinds of approval apart.
const SIGNED_RECORD: &str = "signed_record";

#[derive(Serialize, Deserialize)]
struct ApprovalPayload {
    binding: serde_json::Value,
    state: AuthenticationState,
}

/// Length limit for nicknames.
const MAX_NICKNAME: usize = 64;
/// Nickname used when the user leaves it blank.
const DEFAULT_NICKNAME: &str = "Passkey";

/// The passkey engine: one per relying party.
#[derive(Clone)]
pub struct Ceremonies {
    core: WebauthnCore,
    cfg: PasskeyConfig,
    store: SharedCredentialStore,
    challenges: SharedChallengeStore,
    users: SharedUserDirectory,
    clock: Arc<dyn Clock>,
    rng: Arc<dyn RandomSource>,
}

impl fmt::Debug for Ceremonies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ceremonies")
            .field("rp_id", &self.cfg.rp_id)
            .field("rp_origin", &self.cfg.rp_origin)
            .finish_non_exhaustive()
    }
}

impl Ceremonies {
    /// One store for everything.
    pub fn new<S>(
        cfg: PasskeyConfig,
        store: Arc<S>,
        clock: Arc<dyn Clock>,
        rng: Arc<dyn RandomSource>,
    ) -> Self
    where
        S: PasskeyStore + RecoveryCodeStore + ChallengeStore + UserDirectory,
    {
        Self::with_stores(
            cfg,
            SharedCredentialStore::from(Arc::clone(&store)),
            SharedChallengeStore::from(Arc::clone(&store)),
            SharedUserDirectory::from(store),
            clock,
            rng,
        )
    }

    /// Separate stores.
    #[must_use]
    pub fn with_stores(
        cfg: PasskeyConfig,
        store: SharedCredentialStore,
        challenges: SharedChallengeStore,
        users: SharedUserDirectory,
        clock: Arc<dyn Clock>,
        rng: Arc<dyn RandomSource>,
    ) -> Self {
        let core = WebauthnCore::new_unsafe_experts_only(
            &cfg.rp_name,
            &cfg.rp_id,
            vec![cfg.rp_origin.clone()],
            cfg.challenge_ttl,
            Some(false),
            Some(false),
        );
        Self {
            core,
            cfg,
            store,
            challenges,
            users,
            clock,
            rng,
        }
    }

    /// The relying party.
    #[must_use]
    pub const fn config(&self) -> &PasskeyConfig {
        &self.cfg
    }

    /// The stable `user.id` handed to authenticators: the first 16 bytes of
    /// `SHA-256(user_id)` as a UUID, so it never carries the subject in clear.
    #[must_use]
    pub fn user_handle(user: &UserId) -> uuid::Uuid {
        let digest = Sha256::digest(user.as_str().as_bytes());
        uuid::Uuid::from_slice(&digest[..16]).unwrap_or_default()
    }

    /// Begin registering a passkey for a signed-in user.
    ///
    /// # Errors
    /// Store failures, or an identity with neither email nor subject.
    pub async fn register_start(
        &self,
        identity: &Identity,
    ) -> Result<RegistrationStart, PasskeyError> {
        let user_id = identity.user_id();
        let name = identity
            .email
            .clone()
            .unwrap_or_else(|| identity.subject.clone());
        let display = identity
            .display_name
            .clone()
            .unwrap_or_else(|| name.clone());
        let existing = self.store.credentials_for_user(&user_id).await?;
        let exclude: Vec<Vec<u8>> = existing
            .iter()
            .map(|c| c.credential_id.as_bytes().to_vec())
            .collect();
        let handle = Self::user_handle(&user_id);
        let builder = self
            .core
            .new_challenge_register_builder(handle.as_bytes(), &name, &display)
            .map_err(|e| PasskeyError::Config(e.to_string()))?
            .attestation(AttestationConveyancePreference::None)
            .user_verification_policy(self.cfg.user_verification_policy())
            .exclude_credentials((!exclude.is_empty()).then_some(exclude))
            .require_resident_key(true);
        let (public_key, state) = self
            .core
            .generate_challenge_register(builder)
            .map_err(|e| PasskeyError::Config(e.to_string()))?;
        let challenge_id = self
            .issue_challenge(
                ChallengeKind::PasskeyRegister,
                Some(user_id.clone()),
                &RegisterPayload { state },
                self.cfg.challenge_ttl,
            )
            .await?;
        tracing::debug!(target: "mbr_auth", user = %user_id, "passkey registration started");
        Ok(RegistrationStart {
            challenge_id,
            public_key,
        })
    }

    /// Finish registration: verify the attestation, store the credential and, for a first
    /// passkey, mint recovery codes.
    ///
    /// # Errors
    /// `invalid_state` for an unknown, expired or foreign challenge; `invalid_nickname`;
    /// `user_verification_required`; `invalid_credential` for anything the verifier rejects;
    /// `unknown_user` when the user is no longer in the directory.
    pub async fn register_finish(
        &self,
        user: &UserId,
        challenge_id: &str,
        nickname: &str,
        credential: &RegisterPublicKeyCredential,
    ) -> Result<RegistrationOutcome, PasskeyError> {
        let nickname = normalise_nickname(nickname)?;
        let now = self.clock.now();
        let challenge = self
            .challenges
            .take(challenge_id, ChallengeKind::PasskeyRegister, now)
            .await?
            .ok_or(AuthError::InvalidState)?;
        if challenge.user_id.as_ref() != Some(user) {
            return Err(AuthError::InvalidState.into());
        }
        let payload: RegisterPayload =
            serde_json::from_value(challenge.payload).map_err(StoreError::serialization)?;
        let verified = self
            .core
            .register_credential(credential, &payload.state, None)
            .map_err(PasskeyError::from_webauthn)?;

        let record = PasskeyCredential {
            credential_id: CredentialId::new(verified.cred_id.clone()),
            user_id: user.clone(),
            nickname,
            public_key: serde_json::to_value(&verified).map_err(StoreError::serialization)?,
            sign_count: verified.counter,
            counter_supported: verified.counter > 0,
            transports: transport_names(credential.response.transports.as_deref()),
            backup_eligible: verified.backup_eligible,
            backup_state: verified.backup_state,
            aaguid: aaguid_from_attestation(&credential.response.attestation_object),
            created_at: now,
            last_used_at: None,
            cloned_at: None,
        };
        let first = self.store.credentials_for_user(user).await?.is_empty();
        self.store.insert_credential(&record).await?;
        let recovery_codes = if first {
            Some(self.regenerate_recovery_codes(user).await?)
        } else {
            self.ensure_user_remains(user).await?;
            None
        };
        tracing::info!(
            target: "mbr_auth",
            user = %user,
            credential = %record.credential_id,
            first,
            "passkey registered"
        );
        Ok(RegistrationOutcome {
            credential: record,
            recovery_codes,
        })
    }

    /// Begin a discoverable-credential login. `conditional` asks for autofill UI.
    ///
    /// # Errors
    /// Store failures.
    pub async fn login_start(&self, conditional: bool) -> Result<LoginStart, PasskeyError> {
        let builder = self
            .core
            .new_challenge_authenticate_builder(
                Vec::new(),
                Some(self.cfg.user_verification_policy()),
            )
            .map_err(|e| PasskeyError::Config(e.to_string()))?;
        let (mut public_key, state) = self
            .core
            .generate_challenge_authenticate(builder)
            .map_err(|e| PasskeyError::Config(e.to_string()))?;
        public_key.mediation = conditional.then_some(Mediation::Conditional);
        let challenge_id = self
            .issue_challenge(
                ChallengeKind::PasskeyLogin,
                None,
                &LoginPayload { state },
                self.cfg.challenge_ttl,
            )
            .await?;
        Ok(LoginStart {
            challenge_id,
            public_key,
        })
    }

    /// Finish a login: verify the assertion, enforce the counter and bump it.
    ///
    /// # Errors
    /// `invalid_state`; `invalid_credential` for unknown, previously cloned or unverifiable
    /// credentials; `credential_cloned` when the counter went backwards (the credential is
    /// flagged and refuses logins from then on); `user_verification_required`; `unknown_user`.
    pub async fn login_finish(
        &self,
        challenge_id: &str,
        credential: &PublicKeyCredential,
    ) -> Result<LoginOutcome, PasskeyError> {
        let now = self.clock.now();
        let challenge = self
            .challenges
            .take(challenge_id, ChallengeKind::PasskeyLogin, now)
            .await?
            .ok_or(AuthError::InvalidState)?;
        let payload: LoginPayload =
            serde_json::from_value(challenge.payload).map_err(StoreError::serialization)?;
        let used = self
            .verify_assertion(payload.state, credential, None, now)
            .await?;
        let Some(identity) = self.users.find(&used.user_id).await? else {
            return Err(AuthError::UnknownUser.into());
        };
        tracing::info!(target: "mbr_auth", user = %used.user_id, credential = %used.credential_id, "passkey login");
        Ok(LoginOutcome {
            identity,
            credential: used,
        })
    }

    /// Begin a step-up approval for a signed-in `user`. `binding` is stored with the challenge
    /// and handed back by [`Self::approval_finish`]; `ttl` bounds how long the challenge lives.
    ///
    /// # Errors
    /// `passkey_required` when the user has no usable passkey; store failures.
    pub async fn approval_start(
        &self,
        user: &UserId,
        binding: serde_json::Value,
        ttl: Duration,
    ) -> Result<ApprovalStart, PasskeyError> {
        let (public_key, state) = self
            .approval_options(user, self.cfg.user_verification_policy())
            .await?;
        let expires_at = self.clock.now() + ttl;
        let challenge_id = self
            .issue_challenge(
                ChallengeKind::PasskeyApproval,
                Some(user.clone()),
                &ApprovalPayload { binding, state },
                ttl,
            )
            .await?;
        Ok(ApprovalStart {
            challenge_id,
            public_key,
            expires_at,
        })
    }

    /// Finish a step-up approval. The challenge is consumed whatever the outcome, so it can be
    /// tried at most once.
    ///
    /// # Errors
    /// `invalid_state` for an unknown, expired, already used or foreign challenge;
    /// `invalid_credential` for a passkey that is not `expected_user`'s or fails verification;
    /// `credential_cloned`; `user_verification_required`.
    pub async fn approval_finish(
        &self,
        challenge_id: &str,
        credential: &PublicKeyCredential,
        expected_user: &UserId,
    ) -> Result<ApprovalOutcome, PasskeyError> {
        let now = self.clock.now();
        let payload = self.take_approval(challenge_id, expected_user, now).await?;
        if payload.get(SIGNED_RECORD).is_some() {
            return Err(AuthError::InvalidState.into());
        }
        let payload: ApprovalPayload =
            serde_json::from_value(payload).map_err(StoreError::serialization)?;
        let used = self
            .verify_assertion(payload.state, credential, Some(expected_user), now)
            .await?;
        tracing::debug!(target: "mbr_auth", user = %expected_user, credential = %used.credential_id, "passkey approval verified");
        Ok(ApprovalOutcome {
            binding: payload.binding,
            credential: used,
        })
    }

    /// Begin an approval that another program can verify with `mbr-auth-passkeys-verify`: the
    /// passkey signs the hash of `record` itself. User verification is always required, and the
    /// challenge lives for `ttl` or until the record expires, whichever comes first.
    ///
    /// # Errors
    /// `invalid_state` when the record has expired; `passkey_required` when the user has no
    /// usable passkey; store failures.
    pub async fn signed_approval_start(
        &self,
        user: &UserId,
        record: &ApprovalRecord,
        ttl: Duration,
    ) -> Result<ApprovalStart, PasskeyError> {
        let now = self.clock.now();
        let ttl = ttl.min(record.remaining(now));
        if ttl.is_zero() {
            return Err(AuthError::InvalidState.into());
        }
        let (mut public_key, _) = self
            .approval_options(user, UserVerificationPolicy::Required)
            .await?;
        public_key.public_key.challenge = record.challenge().to_vec();
        let signed_record =
            String::from_utf8(record.to_bytes()).map_err(StoreError::serialization)?;
        let challenge_id = self
            .issue_challenge(
                ChallengeKind::PasskeyApproval,
                Some(user.clone()),
                &serde_json::json!({ SIGNED_RECORD: signed_record }),
                ttl,
            )
            .await?;
        Ok(ApprovalStart {
            challenge_id,
            public_key,
            expires_at: now + ttl,
        })
    }

    /// Finish an approval begun with [`Self::signed_approval_start`]. The challenge is consumed
    /// whatever the outcome. Pass the outcome's record bytes and assertion on to the program
    /// that verifies them.
    ///
    /// # Errors
    /// As [`Self::approval_finish`]. A challenge from [`Self::approval_start`] is
    /// `invalid_state`, and so is a record that has expired since.
    pub async fn signed_approval_finish(
        &self,
        challenge_id: &str,
        credential: &PublicKeyCredential,
        expected_user: &UserId,
    ) -> Result<SignedApprovalOutcome, PasskeyError> {
        let now = self.clock.now();
        let payload = self.take_approval(challenge_id, expected_user, now).await?;
        let record = payload
            .get(SIGNED_RECORD)
            .and_then(serde_json::Value::as_str)
            .ok_or(AuthError::InvalidState)?;
        let stored = self
            .usable_credential(credential, Some(expected_user))
            .await?;
        let assertion = SignedAssertion::from(credential);
        let context = ApprovalRecord::parse(record.as_bytes())
            .map_err(StoreError::serialization)?
            .context()
            .to_owned();
        let verified = ApprovalVerifier::new(context, &self.cfg.rp_id, &self.cfg.rp_origin)
            .map_err(|e| PasskeyError::Config(e.to_string()))?
            .verify(record.as_bytes(), &assertion, &stored.public_key)
            .map_err(PasskeyError::from_verify)?;
        if verified.record.is_expired(now) {
            return Err(AuthError::InvalidState.into());
        }
        let used = self
            .record_use(stored, verified.sign_count, verified.backup_state, now)
            .await?;
        tracing::debug!(target: "mbr_auth", user = %expected_user, credential = %used.credential_id, "signed passkey approval verified");
        Ok(SignedApprovalOutcome {
            record: verified.record,
            assertion,
            credential: used,
        })
    }

    /// Request options that allow any of the user's usable passkeys.
    async fn approval_options(
        &self,
        user: &UserId,
        policy: UserVerificationPolicy,
    ) -> Result<(RequestChallengeResponse, AuthenticationState), PasskeyError> {
        let allowed = self
            .store
            .credentials_for_user(user)
            .await?
            .into_iter()
            .filter(|c| c.cloned_at.is_none())
            .map(|c| serde_json::from_value::<Credential>(c.public_key))
            .collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::serialization)?;
        if allowed.is_empty() {
            return Err(PasskeyError::PasskeyRequired);
        }
        let builder = self
            .core
            .new_challenge_authenticate_builder(allowed, Some(policy))
            .map_err(|e| PasskeyError::Config(e.to_string()))?;
        self.core
            .generate_challenge_authenticate(builder)
            .map_err(|e| PasskeyError::Config(e.to_string()))
    }

    /// Consume `user`'s approval challenge and return its payload.
    async fn take_approval(
        &self,
        challenge_id: &str,
        user: &UserId,
        now: SystemTime,
    ) -> Result<serde_json::Value, PasskeyError> {
        let challenge = self
            .challenges
            .take(challenge_id, ChallengeKind::PasskeyApproval, now)
            .await?
            .ok_or(AuthError::InvalidState)?;
        if challenge.user_id.as_ref() != Some(user) {
            return Err(AuthError::InvalidState.into());
        }
        Ok(challenge.payload)
    }

    /// The assertion checks login and approval share: a known, unflagged credential (owned by
    /// `owner` when given), a valid signature, and a counter that moved forward. Bumps the
    /// stored counter and returns the updated credential.
    async fn verify_assertion(
        &self,
        mut state: AuthenticationState,
        credential: &PublicKeyCredential,
        owner: Option<&UserId>,
        now: SystemTime,
    ) -> Result<PasskeyCredential, PasskeyError> {
        // The library checks this for registration only.
        if from_another_sites_frame(credential) {
            tracing::warn!(target: "mbr_auth", "assertion made in another site's frame");
            return Err(AuthError::InvalidCredential.into());
        }
        let stored = self.usable_credential(credential, owner).await?;
        let known: Credential =
            serde_json::from_value(stored.public_key.clone()).map_err(StoreError::serialization)?;
        state.set_allowed_credentials(vec![known.clone()]);

        let result = match self
            .core
            .authenticate_single_credential(credential, &state, &known)
        {
            Ok(r) => r,
            Err(WebauthnError::CredentialPossibleCompromise) => {
                return Err(self.flag(&stored, now).await);
            }
            Err(e) => return Err(PasskeyError::from_webauthn(e)),
        };
        self.record_use(stored, result.counter(), result.backup_state(), now)
            .await
    }

    /// The stored credential an assertion claims to be from: known, `owner`'s when given, and
    /// not flagged as cloned.
    async fn usable_credential(
        &self,
        credential: &PublicKeyCredential,
        owner: Option<&UserId>,
    ) -> Result<PasskeyCredential, PasskeyError> {
        let id = CredentialId::new(credential.raw_id.clone());
        let Some(stored) = self.store.find_by_credential_id(&id).await? else {
            tracing::debug!(target: "mbr_auth", credential = %id, "unknown passkey");
            return Err(AuthError::InvalidCredential.into());
        };
        if owner.is_some_and(|o| o != &stored.user_id) {
            tracing::warn!(target: "mbr_auth", credential = %id, "assertion with another user's passkey");
            return Err(AuthError::InvalidCredential.into());
        }
        if stored.cloned_at.is_some() {
            tracing::warn!(target: "mbr_auth", credential = %id, user = %stored.user_id, "assertion with a flagged passkey");
            return Err(AuthError::InvalidCredential.into());
        }
        Ok(stored)
    }

    /// After a verified assertion: refuse and flag a counter that didn't move forward, else
    /// store it and return the updated credential.
    async fn record_use(
        &self,
        stored: PasskeyCredential,
        counter: u32,
        backup_state: bool,
        now: SystemTime,
    ) -> Result<PasskeyCredential, PasskeyError> {
        let tracks = stored.counter_supported || stored.sign_count > 0 || counter > 0;
        if tracks && counter <= stored.sign_count {
            return Err(self.flag(&stored, now).await);
        }
        self.store
            .update_sign_count(&stored.credential_id, counter, backup_state, now)
            .await?;
        Ok(PasskeyCredential {
            sign_count: counter,
            backup_state,
            last_used_at: Some(now),
            ..stored
        })
    }

    /// A user's passkeys and remaining recovery codes.
    ///
    /// # Errors
    /// Store failures.
    pub async fn list(&self, user: &UserId) -> Result<Listing, PasskeyError> {
        Ok(Listing {
            passkeys: self.store.credentials_for_user(user).await?,
            recovery_codes_remaining: self.store.unused_count(user).await?,
        })
    }

    /// Rename a passkey.
    ///
    /// # Errors
    /// `invalid_nickname`; `not_found` when the credential is not this user's.
    pub async fn rename(
        &self,
        user: &UserId,
        id: &CredentialId,
        nickname: &str,
    ) -> Result<PasskeyCredential, PasskeyError> {
        let nickname = normalise_nickname(nickname)?;
        if !self.store.rename(user, id, &nickname).await? {
            return Err(PasskeyError::NotFound);
        }
        self.store
            .find_by_credential_id(id)
            .await?
            .filter(|c| &c.user_id == user)
            .ok_or(PasskeyError::NotFound)
    }

    /// Delete a passkey. `has_other_login` says whether the user can still sign in another way
    /// (an identity provider is configured); without it the last usable passkey is kept.
    ///
    /// # Errors
    /// `not_found`; `last_credential`.
    pub async fn delete(
        &self,
        user: &UserId,
        id: &CredentialId,
        has_other_login: bool,
    ) -> Result<(), PasskeyError> {
        let creds = self.store.credentials_for_user(user).await?;
        if !creds.iter().any(|c| &c.credential_id == id) {
            return Err(PasskeyError::NotFound);
        }
        let other_usable = creds
            .iter()
            .any(|c| &c.credential_id != id && c.cloned_at.is_none());
        if !other_usable && !has_other_login {
            return Err(AuthError::LastCredential.into());
        }
        if !self.store.delete(user, id).await? {
            return Err(PasskeyError::NotFound);
        }
        tracing::info!(target: "mbr_auth", user = %user, credential = %id, "passkey deleted");
        Ok(())
    }

    /// Delete every passkey and recovery code of `user`, for when the user is removed.
    ///
    /// Remove them from the directory first: a registration still in flight then finds them
    /// gone and cleans up after itself.
    ///
    /// # Errors
    /// Store failures.
    pub async fn forget(&self, user: &UserId) -> Result<(), StoreError> {
        for credential in self.store.credentials_for_user(user).await? {
            self.store.delete(user, &credential.credential_id).await?;
        }
        self.store.replace_all(user, &[], self.clock.now()).await
    }

    /// Checked after a write, so that a removal running alongside can't leave a way in that
    /// would work again if the same person were invited back.
    async fn ensure_user_remains(&self, user: &UserId) -> Result<(), PasskeyError> {
        if self.users.find(user).await?.is_some() {
            return Ok(());
        }
        self.forget(user).await?;
        Err(AuthError::UnknownUser.into())
    }

    /// Replace the user's recovery codes with ten fresh ones.
    ///
    /// # Errors
    /// Store failures; `unknown_user` when the user is no longer in the directory.
    pub async fn regenerate_recovery_codes(
        &self,
        user: &UserId,
    ) -> Result<Vec<RecoveryCode>, PasskeyError> {
        let codes = RecoveryCodes::generate(self.rng.as_ref());
        let hashes: Vec<TokenHash> = codes.iter().map(RecoveryCode::hash).collect();
        self.store
            .replace_all(user, &hashes, self.clock.now())
            .await?;
        self.ensure_user_remains(user).await?;
        tracing::info!(target: "mbr_auth", user = %user, "recovery codes regenerated");
        Ok(codes)
    }

    /// Burn a recovery code and return its owner. Malformed and unknown codes take the same
    /// path and the same time.
    ///
    /// # Errors
    /// `invalid_recovery_code`; `unknown_user`.
    pub async fn consume_recovery_code(&self, code: &str) -> Result<Identity, PasskeyError> {
        let now = self.clock.now();
        let (hash, well_formed) = RecoveryCodes::normalise(code).map_or_else(
            |_| (RecoveryCodes::hash("invalid"), false),
            |n| (RecoveryCodes::hash(&n), true),
        );
        let owner = self.store.consume(&hash, now).await?;
        let Some(user) = owner.filter(|_| well_formed) else {
            tracing::warn!(target: "mbr_auth", "recovery code rejected");
            return Err(AuthError::InvalidRecoveryCode.into());
        };
        let Some(identity) = self.users.find(&user).await? else {
            return Err(AuthError::UnknownUser.into());
        };
        tracing::info!(target: "mbr_auth", user = %user, "recovery code used");
        Ok(identity)
    }

    async fn flag(&self, stored: &PasskeyCredential, now: SystemTime) -> PasskeyError {
        tracing::warn!(
            target: "mbr_auth",
            user = %stored.user_id,
            credential = %stored.credential_id,
            "signature counter went backwards: passkey flagged as cloned"
        );
        match self.store.flag_cloned(&stored.credential_id, now).await {
            Ok(()) => AuthError::CredentialCloned.into(),
            Err(e) => e.into(),
        }
    }

    async fn issue_challenge<P: Serialize + Sync>(
        &self,
        kind: ChallengeKind,
        user_id: Option<UserId>,
        payload: &P,
        ttl: Duration,
    ) -> Result<String, PasskeyError> {
        let now = self.clock.now();
        let id = URL_SAFE_NO_PAD.encode(self.rng.bytes::<32>());
        let payload = serde_json::to_value(payload).map_err(StoreError::serialization)?;
        let challenge = Challenge {
            id: id.clone(),
            kind,
            user_id,
            payload,
            created_at: now,
            expires_at: now + ttl,
        };
        self.challenges.insert(&challenge).await?;
        Ok(id)
    }
}

fn normalise_nickname(raw: &str) -> Result<String, PasskeyError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_NICKNAME.to_owned());
    }
    if trimmed.chars().count() > MAX_NICKNAME || trimmed.chars().any(char::is_control) {
        return Err(PasskeyError::InvalidNickname);
    }
    Ok(trimmed.to_owned())
}

fn transport_names(
    transports: Option<&[webauthn_rs_proto::AuthenticatorTransport]>,
) -> Vec<String> {
    transports
        .unwrap_or_default()
        .iter()
        .filter_map(|t| serde_json::to_value(t).ok())
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// The AAGUID from the attestation object's `authData`, when the attested-credential-data
/// flag is set and the id is not all zeros (platform authenticators mostly report zeros).
fn aaguid_from_attestation(attestation_object: &[u8]) -> Option<uuid::Uuid> {
    const FLAGS: usize = 32;
    const AT: u8 = 0x40;
    const AAGUID: std::ops::Range<usize> = 37..53;
    let value: serde_cbor_2::Value = serde_cbor_2::from_slice(attestation_object).ok()?;
    let serde_cbor_2::Value::Map(map) = value else {
        return None;
    };
    let serde_cbor_2::Value::Bytes(auth_data) =
        map.get(&serde_cbor_2::Value::Text("authData".to_owned()))?
    else {
        return None;
    };
    if auth_data.len() < AAGUID.end || auth_data[FLAGS] & AT == 0 {
        return None;
    }
    let id = uuid::Uuid::from_slice(&auth_data[AAGUID]).ok()?;
    (!id.is_nil()).then_some(id)
}
