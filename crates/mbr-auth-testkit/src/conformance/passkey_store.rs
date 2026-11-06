//! `passkey_store_conformance!`: rows P1–P7 and R1–R3 of
//! `specs/006-auth/contracts/session-store.md`.

use std::time::{Duration, SystemTime};

use mbr_auth_core::session::UserDirectory;
use mbr_auth_core::{
    CredentialId, PasskeyCredential, PasskeyStore, RecoveryCodeStore, StoreError, TokenHash, UserId,
};
use mbr_testkit::{Clock as _, FakeClock};
use serde_json::json;

use super::session_store::identity;

/// Every port a passkey-store adapter must implement.
pub trait PasskeyAdapter:
    PasskeyStore + RecoveryCodeStore + UserDirectory + Send + Sync + 'static
{
}
impl<T> PasskeyAdapter for T where
    T: PasskeyStore + RecoveryCodeStore + UserDirectory + Send + Sync + 'static
{
}

fn unwrap<T>(r: Result<T, StoreError>) -> T {
    r.unwrap_or_else(|e| panic!("store error: {e:?}"))
}

/// A credential for `user` created at `now`, distinguished by `n`.
#[must_use]
pub fn credential(user: &UserId, now: SystemTime, n: u8) -> PasskeyCredential {
    PasskeyCredential {
        credential_id: CredentialId::new(vec![n; 16]),
        user_id: user.clone(),
        nickname: format!("key-{n}"),
        public_key: json!({ "kty": "EC", "crv": "P-256", "x": format!("x{n}"), "y": "y" }),
        sign_count: u32::from(n),
        counter_supported: n.is_multiple_of(2),
        transports: vec!["internal".to_owned(), "hybrid".to_owned()],
        backup_eligible: true,
        backup_state: false,
        aaguid: Some(uuid::Uuid::from_bytes([n; 16])),
        created_at: now,
        last_used_at: None,
        cloned_at: None,
    }
}

/// Ten recovery-code hashes for `seed`.
#[must_use]
pub fn hashes(seed: &str) -> Vec<TokenHash> {
    (0..10)
        .map(|i| TokenHash::of_str(&format!("{seed}-{i}")))
        .collect()
}

/// P1.
pub async fn credential_roundtrip<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let c = credential(&user, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    assert_eq!(
        unwrap(store.find_by_credential_id(&c.credential_id).await),
        Some(c)
    );
}

/// P2.
pub async fn credential_conflict<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let c = credential(&user, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    assert!(matches!(
        store.insert_credential(&c).await,
        Err(StoreError::Conflict)
    ));
}

/// P3.
pub async fn credentials_for_user<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let alice = identity("alice").user_id();
    let bob = identity("bob").user_id();
    let a_new = credential(&alice, now + Duration::from_secs(10), 1);
    let a_old = credential(&alice, now, 2);
    let b = credential(&bob, now, 3);
    for c in [&a_new, &a_old, &b] {
        unwrap(store.insert_credential(c).await);
    }
    let got: Vec<_> = unwrap(store.credentials_for_user(&alice).await)
        .into_iter()
        .map(|c| c.credential_id)
        .collect();
    assert_eq!(got, vec![a_old.credential_id, a_new.credential_id]);
    assert_eq!(
        unwrap(
            store
                .credentials_for_user(&identity("ghost").user_id())
                .await
        ),
        [] as [PasskeyCredential; 0]
    );
}

/// P4.
pub async fn update_sign_count<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let c = credential(&user, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    clock.advance(Duration::from_secs(5));
    let used_at = clock.now();
    unwrap(
        store
            .update_sign_count(&c.credential_id, 42, true, used_at)
            .await,
    );
    let found = unwrap(store.find_by_credential_id(&c.credential_id).await).expect("present");
    let mut expected = c;
    expected.sign_count = 42;
    expected.backup_state = true;
    expected.last_used_at = Some(used_at);
    assert_eq!(found, expected);
}

/// P5.
pub async fn flag_cloned<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let c = credential(&user, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    let at = clock.now() + Duration::from_secs(1);
    unwrap(store.flag_cloned(&c.credential_id, at).await);
    let found = unwrap(store.find_by_credential_id(&c.credential_id).await).expect("present");
    assert_eq!(found.cloned_at, Some(at));
}

/// P6.
pub async fn delete_scoped_to_user<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let alice = identity("alice").user_id();
    let bob = identity("bob").user_id();
    let c = credential(&alice, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    assert!(
        !unwrap(store.delete(&bob, &c.credential_id).await),
        "wrong user"
    );
    assert!(unwrap(store.find_by_credential_id(&c.credential_id).await).is_some());
    assert!(unwrap(store.delete(&alice, &c.credential_id).await));
    assert!(
        !unwrap(store.delete(&alice, &c.credential_id).await),
        "already gone"
    );
    assert!(unwrap(store.find_by_credential_id(&c.credential_id).await).is_none());
}

/// P7.
pub async fn rename_scoped_to_user<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let alice = identity("alice").user_id();
    let bob = identity("bob").user_id();
    let c = credential(&alice, clock.now(), 1);
    unwrap(store.insert_credential(&c).await);
    assert!(!unwrap(
        store.rename(&bob, &c.credential_id, "stolen").await
    ));
    assert!(unwrap(
        store.rename(&alice, &c.credential_id, "laptop").await
    ));
    let found = unwrap(store.find_by_credential_id(&c.credential_id).await).expect("present");
    assert_eq!(found.nickname, "laptop");
    let mut expected = c;
    "laptop".clone_into(&mut expected.nickname);
    assert_eq!(found, expected, "only the nickname changed");
}

/// R1.
pub async fn recovery_replace_all<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let now = clock.now();
    let first = hashes("first");
    unwrap(store.replace_all(&user, &first, now).await);
    assert_eq!(unwrap(store.unused_count(&user).await), 10);
    let second = hashes("second");
    unwrap(store.replace_all(&user, &second, now).await);
    assert_eq!(unwrap(store.unused_count(&user).await), 10);
    assert_eq!(
        unwrap(store.consume(&first[0], now).await),
        None,
        "old codes are gone"
    );
    assert_eq!(unwrap(store.consume(&second[0], now).await), Some(user));
}

/// R2.
pub async fn recovery_consume_once<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let user = identity("alice").user_id();
    let now = clock.now();
    let codes = hashes("codes");
    unwrap(store.replace_all(&user, &codes, now).await);
    assert_eq!(
        unwrap(store.consume(&codes[3], now).await),
        Some(user.clone())
    );
    assert_eq!(unwrap(store.consume(&codes[3], now).await), None);
    assert_eq!(unwrap(store.unused_count(&user).await), 9);
    assert_eq!(
        unwrap(store.consume(&TokenHash::of_str("unknown"), now).await),
        None
    );
}

/// R3.
pub async fn cascade_on_user_delete<S: PasskeyAdapter>(store: &S, clock: &FakeClock) {
    let id = identity("alice");
    let user = id.user_id();
    let now = clock.now();
    unwrap(store.upsert(&id).await);
    let c = credential(&user, now, 1);
    unwrap(store.insert_credential(&c).await);
    unwrap(store.replace_all(&user, &hashes("r3"), now).await);
    assert!(unwrap(store.remove(&user).await), "user existed");
    assert_eq!(
        unwrap(store.credentials_for_user(&user).await),
        [] as [PasskeyCredential; 0]
    );
    assert!(unwrap(store.find_by_credential_id(&c.credential_id).await).is_none());
    assert_eq!(unwrap(store.unused_count(&user).await), 0);
    assert_eq!(unwrap(store.consume(&hashes("r3")[0], now).await), None);
}

/// Generate the passkey/recovery-store conformance suite as `mod $name`.
#[macro_export]
macro_rules! passkey_store_conformance {
    ($name:ident, $factory:expr) => {
        mod $name {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__passkey_store_tests! {
                $factory;
                credential_roundtrip, credential_conflict, credentials_for_user, update_sign_count,
                flag_cloned, delete_scoped_to_user, rename_scoped_to_user, recovery_replace_all,
                recovery_consume_once, cascade_on_user_delete
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __passkey_store_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $test() {
                let clock = $crate::FakeClock::new(
                    ::std::time::UNIX_EPOCH + ::std::time::Duration::from_secs(1_700_000_000),
                );
                let store = $crate::__ready!(($factory).await);
                $crate::conformance::passkey_store::$test(&store, &clock).await;
            }
        )+
    };
}
