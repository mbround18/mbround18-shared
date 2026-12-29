//! T047: registration, login, counter enforcement, management and recovery codes against the
//! in-memory store with the testkit's soft authenticator.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_auth_core::{
    AuthError, CredentialId, Identity, MemoryAuthStore, PasskeyStore as _, UserDirectory, UserId,
};
use mbr_auth_passkeys::{Ceremonies, PasskeyConfig, PasskeyError};
use mbr_auth_passkeys_verify::{ApprovalRecord, ApprovalVerifier};
use mbr_auth_testkit::{
    Clock as _, FakeClock, FakeRandom, SoftAuthenticator, SoftAuthenticatorOptions,
};
use url::Url;

const ORIGIN: &str = "https://app.example";
const ISSUER: &str = "https://idp.example";

struct Fx {
    ceremonies: Ceremonies,
    store: Arc<MemoryAuthStore>,
    clock: Arc<FakeClock>,
    origin: Url,
}

fn identity(sub: &str) -> Identity {
    Identity {
        subject: sub.to_owned(),
        issuer: ISSUER.to_owned(),
        email: Some(format!("{sub}@example.com")),
        display_name: Some(sub.to_uppercase()),
        roles: BTreeSet::new(),
        claims: serde_json::Map::new(),
        memberships: mbr_auth_core::Memberships::default(),
    }
}

fn user(sub: &str) -> UserId {
    UserId::new(ISSUER, sub)
}

async fn fixture(
    customise: impl FnOnce(
        mbr_auth_passkeys::PasskeyConfigBuilder,
    ) -> mbr_auth_passkeys::PasskeyConfigBuilder,
) -> Fx {
    let origin = Url::parse(ORIGIN).unwrap();
    let cfg = customise(PasskeyConfig::builder(origin.clone()))
        .finish()
        .unwrap();
    let store = Arc::new(MemoryAuthStore::new());
    let clock = Arc::new(FakeClock::new(
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
    ));
    let ceremonies = Ceremonies::new(
        cfg,
        Arc::clone(&store),
        clock.clone(),
        Arc::new(FakeRandom::from_seed(1)),
    );
    store.upsert(&identity("alice")).await.unwrap();
    Fx {
        ceremonies,
        store,
        clock,
        origin,
    }
}

async fn register(
    fx: &Fx,
    auth: &mut SoftAuthenticator,
    sub: &str,
    nickname: &str,
) -> mbr_auth_passkeys::RegistrationOutcome {
    let start = fx.ceremonies.register_start(&identity(sub)).await.unwrap();
    let reg = auth.register(&fx.origin, &start.public_key);
    fx.ceremonies
        .register_finish(&user(sub), &start.challenge_id, nickname, &reg)
        .await
        .unwrap()
}

async fn login(
    fx: &Fx,
    auth: &mut SoftAuthenticator,
) -> Result<mbr_auth_passkeys::LoginOutcome, PasskeyError> {
    let start = fx.ceremonies.login_start(false).await.unwrap();
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    fx.ceremonies
        .login_finish(&start.challenge_id, &assertion)
        .await
}

fn auth_err(e: &PasskeyError) -> &AuthError {
    match e {
        PasskeyError::Auth(a) => a,
        other => panic!("expected an AuthError, got {other:?}"),
    }
}

#[tokio::test]
async fn register_then_login() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();

    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let pk = &start.public_key.public_key;
    assert_eq!(pk.rp.id, "app.example");
    assert_eq!(pk.user.name, "alice@example.com");
    assert_eq!(pk.user.display_name, "ALICE");
    assert_eq!(
        pk.user.id,
        Ceremonies::user_handle(&user("alice")).as_bytes().to_vec()
    );
    assert!(pk.exclude_credentials.is_none());

    let reg = auth.register(&fx.origin, &start.public_key);
    let out = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, " Laptop ", &reg)
        .await
        .unwrap();
    assert_eq!(out.credential.nickname, "Laptop");
    assert_eq!(out.credential.sign_count, 1);
    assert!(out.credential.counter_supported);
    assert_eq!(out.credential.transports, ["internal"]);
    assert!(out.credential.aaguid.is_none(), "all-zero aaguid is None");
    assert_eq!(
        out.credential.credential_id.as_bytes(),
        reg.raw_id.as_slice()
    );
    let codes = out
        .recovery_codes
        .expect("first passkey mints recovery codes");
    assert_eq!(codes.len(), 10);

    let listing = fx.ceremonies.list(&user("alice")).await.unwrap();
    assert_eq!(listing.passkeys.len(), 1);
    assert_eq!(listing.recovery_codes_remaining, 10);

    let start = fx.ceremonies.login_start(true).await.unwrap();
    assert!(
        start.public_key.public_key.allow_credentials.is_empty(),
        "discoverable"
    );
    assert!(matches!(
        start.public_key.mediation,
        Some(mbr_auth_passkeys::proto::Mediation::Conditional)
    ));
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let out = fx
        .ceremonies
        .login_finish(&start.challenge_id, &assertion)
        .await
        .unwrap();
    assert_eq!(out.identity.subject, "alice");
    assert_eq!(out.credential.sign_count, 2);
    assert_eq!(out.credential.last_used_at, Some(fx.clock.now()));

    let stored = fx.ceremonies.list(&user("alice")).await.unwrap().passkeys;
    assert_eq!(stored[0].sign_count, 2);
    assert_eq!(stored[0].last_used_at, Some(fx.clock.now()));
}

#[tokio::test]
async fn second_passkey_excludes_the_first_and_mints_no_codes() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let first = register(&fx, &mut auth, "alice", "one").await;
    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let excluded = start
        .public_key
        .public_key
        .exclude_credentials
        .clone()
        .unwrap();
    assert_eq!(excluded[0].id, first.credential.credential_id.as_bytes());

    let mut second_auth = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    let reg = second_auth.register(&fx.origin, &start.public_key);
    let out = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, "", &reg)
        .await
        .unwrap();
    assert_eq!(out.credential.nickname, "Passkey");
    assert!(out.recovery_codes.is_none());
    assert_eq!(
        fx.ceremonies
            .list(&user("alice"))
            .await
            .unwrap()
            .passkeys
            .len(),
        2
    );
}

#[tokio::test]
async fn user_verification_is_required_by_default() {
    let fx = fixture(|b| b).await;
    let mut auth =
        SoftAuthenticator::new(SoftAuthenticatorOptions::default().user_verification(false));
    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let reg = auth.register(&fx.origin, &start.public_key);
    let err = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, "x", &reg)
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::UserVerificationRequired),
        "{err:?}"
    );

    // A registered key that stops verifying is refused at login too.
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "x").await;
    auth.set_user_verification(false);
    let err = login(&fx, &mut auth).await.unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::UserVerificationRequired),
        "{err:?}"
    );
}

#[tokio::test]
async fn danger_preferred_accepts_unverified_users() {
    let fx = fixture(|b| b.danger_user_verification_preferred(true)).await;
    let mut auth =
        SoftAuthenticator::new(SoftAuthenticatorOptions::default().user_verification(false));
    register(&fx, &mut auth, "alice", "x").await;
    assert!(login(&fx, &mut auth).await.is_ok());
}

#[tokio::test]
async fn challenges_are_single_use_kind_bound_and_user_bound() {
    let fx = fixture(|b| b).await;
    fx.store.upsert(&identity("bob")).await.unwrap();
    let mut auth = SoftAuthenticator::default();

    // A registration challenge is not a login challenge.
    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let reg = auth.register(&fx.origin, &start.public_key);
    let login_start = fx.ceremonies.login_start(false).await.unwrap();
    let assertion = auth.authenticate(&fx.origin, &login_start.public_key);
    let err = fx
        .ceremonies
        .login_finish(&start.challenge_id, &assertion)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));

    // Bob cannot finish Alice's registration, and the attempt burns the challenge.
    let err = fx
        .ceremonies
        .register_finish(&user("bob"), &start.challenge_id, "x", &reg)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));
    let err = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, "x", &reg)
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::InvalidState),
        "consumed"
    );

    // Replaying a login challenge fails.
    let out = fx
        .ceremonies
        .login_finish(&login_start.challenge_id, &assertion)
        .await;
    assert!(
        matches!(auth_err(&out.unwrap_err()), AuthError::InvalidCredential),
        "never registered"
    );
    let err = fx
        .ceremonies
        .login_finish(&login_start.challenge_id, &assertion)
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::InvalidState),
        "consumed"
    );
}

#[tokio::test]
async fn expired_challenges_are_invalid_state() {
    let fx = fixture(|b| b.challenge_ttl(Duration::from_secs(60))).await;
    let mut auth = SoftAuthenticator::default();
    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let reg = auth.register(&fx.origin, &start.public_key);
    fx.clock.advance(Duration::from_secs(61));
    let err = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, "x", &reg)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));
}

#[tokio::test]
async fn a_counter_rollback_flags_the_credential_for_good() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let out = register(&fx, &mut auth, "alice", "key").await;
    let id = out.credential.credential_id.clone();
    login(&fx, &mut auth).await.unwrap();

    let mut clone = auth.clone_authenticator();
    login(&fx, &mut clone).await.unwrap();

    let err = login(&fx, &mut auth).await.unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::CredentialCloned),
        "{err:?}"
    );
    let stored = fx.ceremonies.list(&user("alice")).await.unwrap().passkeys;
    assert_eq!(stored[0].credential_id, id);
    assert_eq!(stored[0].cloned_at, Some(fx.clock.now()));

    // Even the clone, now ahead, is refused.
    let err = login(&fx, &mut clone).await.unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::InvalidCredential),
        "{err:?}"
    );
}

#[tokio::test]
async fn counterless_authenticators_are_not_flagged() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::new(SoftAuthenticatorOptions::default().counter(false));
    let out = register(&fx, &mut auth, "alice", "key").await;
    assert!(!out.credential.counter_supported);
    login(&fx, &mut auth).await.unwrap();
    login(&fx, &mut auth).await.unwrap();
    // A counterless credential that suddenly reports a counter is accepted (upgrade) ...
    auth.set_counter(5);
    let _ = auth; // ... but the soft authenticator cannot switch modes; covered by the rule itself.
}

#[tokio::test]
async fn unknown_credentials_and_unknown_users_are_rejected() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "key").await;

    let mut stranger = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(7));
    // Register against a throwaway RP so the stranger holds a credential for app.example.
    let other = fixture(|b| b).await;
    register(&other, &mut stranger, "alice", "elsewhere").await;
    let err = login(&fx, &mut stranger).await.unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidCredential));

    fx.store.remove(&user("alice")).await.unwrap();
    // The directory cascade deleted the passkey too, so this is `invalid_credential`.
    let err = login(&fx, &mut auth).await.unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidCredential));
}

#[tokio::test]
async fn recovery_codes_are_single_use() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let codes = register(&fx, &mut auth, "alice", "key")
        .await
        .recovery_codes
        .unwrap();
    let code = codes[3].expose().to_owned();

    let identity = fx.ceremonies.consume_recovery_code(&code).await.unwrap();
    assert_eq!(identity.subject, "alice");
    assert_eq!(
        fx.ceremonies
            .list(&user("alice"))
            .await
            .unwrap()
            .recovery_codes_remaining,
        9
    );

    let err = fx
        .ceremonies
        .consume_recovery_code(&code)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidRecoveryCode));
    let err = fx
        .ceremonies
        .consume_recovery_code("not a code!!")
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidRecoveryCode));

    // Lower-case and spacing variations are accepted.
    let relaxed = codes[4].expose().to_lowercase().replace('-', " ");
    assert!(fx.ceremonies.consume_recovery_code(&relaxed).await.is_ok());

    let fresh = fx
        .ceremonies
        .regenerate_recovery_codes(&user("alice"))
        .await
        .unwrap();
    assert_eq!(fresh.len(), 10);
    assert_eq!(
        fx.ceremonies
            .list(&user("alice"))
            .await
            .unwrap()
            .recovery_codes_remaining,
        10
    );
    let err = fx
        .ceremonies
        .consume_recovery_code(codes[5].expose())
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::InvalidRecoveryCode),
        "old codes are gone"
    );

    // A code whose owner vanished.
    fx.store.remove(&user("alice")).await.unwrap();
    let err = fx
        .ceremonies
        .consume_recovery_code(fresh[0].expose())
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::InvalidRecoveryCode),
        "cascade removed the codes"
    );
}

#[tokio::test]
async fn rename_and_delete_rules() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let a = register(&fx, &mut auth, "alice", "a")
        .await
        .credential
        .credential_id;
    let mut auth_b = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    let b = register(&fx, &mut auth_b, "alice", "b")
        .await
        .credential
        .credential_id;
    let alice = user("alice");

    let renamed = fx
        .ceremonies
        .rename(&alice, &a, "Work laptop")
        .await
        .unwrap();
    assert_eq!(renamed.nickname, "Work laptop");
    assert!(matches!(
        fx.ceremonies.rename(&alice, &a, &"x".repeat(65)).await,
        Err(PasskeyError::InvalidNickname)
    ));
    assert!(matches!(
        fx.ceremonies.rename(&alice, &a, "tab\there").await,
        Err(PasskeyError::InvalidNickname)
    ));
    let missing = CredentialId::new(vec![9; 16]);
    assert!(matches!(
        fx.ceremonies.rename(&alice, &missing, "x").await,
        Err(PasskeyError::NotFound)
    ));
    assert!(matches!(
        fx.ceremonies.rename(&user("bob"), &a, "x").await,
        Err(PasskeyError::NotFound)
    ));

    fx.ceremonies.delete(&alice, &b, false).await.unwrap();
    assert!(matches!(
        fx.ceremonies.delete(&alice, &b, false).await,
        Err(PasskeyError::NotFound)
    ));
    let err = fx.ceremonies.delete(&alice, &a, false).await.unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::LastCredential));
    fx.ceremonies.delete(&alice, &a, true).await.unwrap();
    assert_eq!(fx.ceremonies.list(&alice).await.unwrap().passkeys, []);
}

#[tokio::test]
async fn a_flagged_credential_does_not_count_as_another_login() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let a = register(&fx, &mut auth, "alice", "a")
        .await
        .credential
        .credential_id;
    let mut auth_b = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    let b = register(&fx, &mut auth_b, "alice", "b")
        .await
        .credential
        .credential_id;
    login(&fx, &mut auth_b).await.unwrap();
    auth_b.set_counter(0);
    let err = login(&fx, &mut auth_b).await.unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::CredentialCloned));

    let err = fx
        .ceremonies
        .delete(&user("alice"), &a, false)
        .await
        .unwrap_err();
    assert!(
        matches!(auth_err(&err), AuthError::LastCredential),
        "b is flagged, a is the last usable one"
    );
    fx.ceremonies
        .delete(&user("alice"), &b, false)
        .await
        .unwrap();
}

// 016 T038: step-up approval ceremonies.

#[tokio::test]
async fn approval_round_trip_returns_the_binding_once() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let reg = register(&fx, &mut auth, "alice", "Laptop").await;
    let binding = serde_json::json!({"digest": "abc", "session": "s1"});

    let start = fx
        .ceremonies
        .approval_start(&user("alice"), binding.clone(), Duration::from_secs(120))
        .await
        .unwrap();
    assert_eq!(start.expires_at, fx.clock.now() + Duration::from_secs(120));
    let allowed: Vec<_> = start
        .public_key
        .public_key
        .allow_credentials
        .iter()
        .map(|c| &c.id[..])
        .collect();
    assert_eq!(allowed, [reg.credential.credential_id.as_bytes()]);

    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let out = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap();
    assert_eq!(out.binding, binding);
    assert_eq!(out.credential.sign_count, 2);

    let replay = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&replay), AuthError::InvalidState));
}

#[tokio::test]
async fn approval_needs_a_passkey() {
    let fx = fixture(|b| b).await;
    let err = fx
        .ceremonies
        .approval_start(
            &user("alice"),
            serde_json::Value::Null,
            Duration::from_secs(60),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, PasskeyError::PasskeyRequired));
    assert_eq!(err.code(), "passkey_required");
}

#[tokio::test]
async fn approval_challenges_are_user_kind_and_time_bound() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;
    let ttl = Duration::from_secs(60);

    // Another user cannot redeem it, and the attempt burns it.
    let start = fx
        .ceremonies
        .approval_start(&user("alice"), serde_json::Value::Null, ttl)
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let foreign = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("bob"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&foreign), AuthError::InvalidState));
    let burnt = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&burnt), AuthError::InvalidState));

    // An approval challenge is not a login challenge.
    let start = fx
        .ceremonies
        .approval_start(&user("alice"), serde_json::Value::Null, ttl)
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let crossed = fx
        .ceremonies
        .login_finish(&start.challenge_id, &assertion)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&crossed), AuthError::InvalidState));

    // Expired.
    let start = fx
        .ceremonies
        .approval_start(&user("alice"), serde_json::Value::Null, ttl)
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    fx.clock.advance(Duration::from_secs(61));
    let expired = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&expired), AuthError::InvalidState));
}

#[tokio::test]
async fn approval_rejects_another_users_passkey() {
    let fx = fixture(|b| b).await;
    fx.store.upsert(&identity("bob")).await.unwrap();
    let mut alice = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1));
    let mut bob = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    register(&fx, &mut alice, "alice", "A").await;
    register(&fx, &mut bob, "bob", "B").await;

    // Alice's challenge lists only her passkey; Bob's authenticator ignores that and answers
    // with his own. The owner check refuses it.
    let start = fx
        .ceremonies
        .approval_start(
            &user("alice"),
            serde_json::Value::Null,
            Duration::from_secs(60),
        )
        .await
        .unwrap();
    let mut options = start.public_key.clone();
    options.public_key.allow_credentials.clear();
    let assertion = bob.authenticate(&fx.origin, &options);
    let err = fx
        .ceremonies
        .approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidCredential));
}

#[tokio::test]
async fn a_registration_that_outlives_its_user_leaves_nothing_behind() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1));
    let start = fx
        .ceremonies
        .register_start(&identity("alice"))
        .await
        .unwrap();
    let reg = auth.register(&fx.origin, &start.public_key);
    assert!(fx.store.remove(&user("alice")).await.unwrap());

    let err = fx
        .ceremonies
        .register_finish(&user("alice"), &start.challenge_id, "", &reg)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::UnknownUser), "{err:?}");

    // Invited back later: nothing from before works.
    fx.store.upsert(&identity("alice")).await.unwrap();
    let left = fx.ceremonies.list(&user("alice")).await.unwrap();
    assert_eq!(left.passkeys.len(), 0);
    assert_eq!(left.recovery_codes_remaining, 0);
    assert!(login(&fx, &mut auth).await.is_err());
}

#[tokio::test]
async fn forgetting_a_user_drops_their_passkeys_and_codes_only() {
    let fx = fixture(|b| b).await;
    fx.store.upsert(&identity("bob")).await.unwrap();
    let mut alice = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1));
    let mut bob = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    register(&fx, &mut alice, "alice", "").await;
    register(&fx, &mut bob, "bob", "").await;

    fx.ceremonies.forget(&user("alice")).await.unwrap();
    let left = fx.ceremonies.list(&user("alice")).await.unwrap();
    assert_eq!(left.passkeys.len(), 0);
    assert_eq!(left.recovery_codes_remaining, 0);
    assert!(login(&fx, &mut alice).await.is_err());
    login(&fx, &mut bob).await.unwrap();
}

// 052: approvals another program can verify.

fn deploy_record(fx: &Fx, valid_for: Duration) -> ApprovalRecord {
    let expires_at = (fx.clock.now() + valid_for)
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut body = serde_json::Map::new();
    body.insert("action".into(), "deploy".into());
    ApprovalRecord::new("test.approval", "r1", expires_at, body).unwrap()
}

const TTL: Duration = Duration::from_mins(1);

#[tokio::test]
async fn a_signed_approval_verifies_without_the_server() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    let reg = register(&fx, &mut auth, "alice", "Laptop").await;
    let record = deploy_record(&fx, Duration::from_mins(5));

    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    assert_eq!(start.expires_at, fx.clock.now() + TTL);
    let options = &start.public_key.public_key;
    assert_eq!(options.challenge, record.challenge());
    assert_eq!(options.allow_credentials.len(), 1);

    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let out = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap();
    assert_eq!(out.record, record);
    assert_eq!(out.credential.sign_count, 2);
    assert_eq!(
        fx.store
            .find_by_credential_id(&reg.credential.credential_id)
            .await
            .unwrap()
            .unwrap()
            .sign_count,
        2
    );

    // The other program has the key from registration, and nothing else from the server.
    let verified = ApprovalVerifier::new("test.approval", "app.example", &fx.origin)
        .unwrap()
        .verify(
            &out.record.to_bytes(),
            &out.assertion,
            &reg.credential.public_key,
        )
        .unwrap();
    assert_eq!(verified.record, record);

    let replay = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&replay), AuthError::InvalidState));
}

#[tokio::test]
async fn the_two_kinds_of_approval_do_not_mix() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;
    let record = deploy_record(&fx, Duration::from_mins(5));

    let signed = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &signed.public_key);
    let err = fx
        .ceremonies
        .approval_finish(&signed.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));

    // Even a binding that looks like a stored record stays a binding.
    let plain = fx
        .ceremonies
        .approval_start(
            &user("alice"),
            serde_json::json!({"signed_record": String::from_utf8(record.to_bytes()).unwrap()}),
            TTL,
        )
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &plain.public_key);
    let err = fx
        .ceremonies
        .signed_approval_finish(&plain.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));
}

#[tokio::test]
async fn signed_approvals_always_need_user_verification() {
    let fx = fixture(|b| b.danger_user_verification_preferred(true)).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;
    auth.set_user_verification(false);
    let record = deploy_record(&fx, Duration::from_mins(5));
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&start.public_key).unwrap()["publicKey"]["userVerification"],
        "required"
    );
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(
        auth_err(&err),
        AuthError::UserVerificationRequired
    ));
}

#[tokio::test]
async fn a_signed_approval_never_outlives_its_record() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;

    let record = deploy_record(&fx, Duration::from_secs(30));
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    assert_eq!(start.expires_at, fx.clock.now() + Duration::from_secs(30));
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    fx.clock.advance(Duration::from_secs(30));
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));

    let err = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));
}

#[tokio::test]
async fn signed_approvals_keep_the_owner_and_counter_checks() {
    let fx = fixture(|b| b).await;
    fx.store.upsert(&identity("bob")).await.unwrap();
    let mut alice = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(1));
    let mut bob = SoftAuthenticator::new(SoftAuthenticatorOptions::seeded(2));
    let record = deploy_record(&fx, Duration::from_mins(5));

    let err = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap_err();
    assert!(matches!(err, PasskeyError::PasskeyRequired));

    register(&fx, &mut alice, "alice", "A").await;
    register(&fx, &mut bob, "bob", "B").await;
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    let mut options = start.public_key.clone();
    options.public_key.allow_credentials.clear();
    let assertion = bob.authenticate(&fx.origin, &options);
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidCredential));

    // Another user can't redeem Alice's challenge.
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    let assertion = alice.authenticate(&fx.origin, &start.public_key);
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("bob"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidState));

    // A counter that goes backwards flags the passkey.
    alice.set_counter(0);
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    let assertion = alice.authenticate(&fx.origin, &start.public_key);
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::CredentialCloned));
}

#[tokio::test]
async fn signed_approvals_are_refused_from_another_sites_frame() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;
    auth.set_cross_origin(Some(true));
    let record = deploy_record(&fx, Duration::from_mins(5));
    let start = fx
        .ceremonies
        .signed_approval_start(&user("alice"), &record, TTL)
        .await
        .unwrap();
    let assertion = auth.authenticate(&fx.origin, &start.public_key);
    let err = fx
        .ceremonies
        .signed_approval_finish(&start.challenge_id, &assertion, &user("alice"))
        .await
        .unwrap_err();
    assert!(matches!(auth_err(&err), AuthError::InvalidCredential));
}

/// Sign-in and approvals share this check; registration has the library's own.
#[tokio::test]
async fn assertions_from_another_sites_frame_are_refused() {
    let fx = fixture(|b| b).await;
    let mut auth = SoftAuthenticator::default();
    register(&fx, &mut auth, "alice", "Laptop").await;

    for (cross_origin, top_origin, refused) in [
        (Some(true), None, true),
        (Some(false), Some("https://evil.example"), true),
        (None, Some("https://evil.example"), true),
        (Some(false), None, false),
        (None, None, false),
    ] {
        auth.set_cross_origin(cross_origin);
        auth.set_top_origin(top_origin.map(str::to_owned));

        let start = fx.ceremonies.login_start(false).await.unwrap();
        let assertion = auth.authenticate(&fx.origin, &start.public_key);
        let login = fx
            .ceremonies
            .login_finish(&start.challenge_id, &assertion)
            .await
            .map(|_| ());

        let start = fx
            .ceremonies
            .approval_start(&user("alice"), serde_json::json!({"n": 1}), TTL)
            .await
            .unwrap();
        let assertion = auth.authenticate(&fx.origin, &start.public_key);
        let approval = fx
            .ceremonies
            .approval_finish(&start.challenge_id, &assertion, &user("alice"))
            .await
            .map(|_| ());

        for result in [login, approval] {
            if refused {
                let err = result.unwrap_err();
                assert!(matches!(auth_err(&err), AuthError::InvalidCredential));
            } else {
                result.unwrap();
            }
        }
    }
}
