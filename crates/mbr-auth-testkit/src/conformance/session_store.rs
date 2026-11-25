//! `session_store_conformance!`: rows S1–S12, U1–U2, C1–C6, H1 of
//! `specs/006-auth/contracts/session-store.md`, plus C7 (016 `peek`) and U3 (016
//! assigned memberships).

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

use mbr_auth_core::session::{Session, SessionScope, SessionStore, UserDirectory};
use mbr_auth_core::token::random_token;
use mbr_auth_core::{
    Challenge, ChallengeKind, ChallengeStore, Identity, Role, StoreError, TokenHash,
};
use mbr_health::{HealthCheck, Status};
use mbr_testkit::{Clock as _, FakeClock, FakeRandom};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::json;

use super::DebugDump;

/// Every port a session-store adapter must implement.
pub trait SessionAdapter:
    SessionStore + UserDirectory + ChallengeStore + HealthCheck + DebugDump + Send + Sync + 'static
{
}
impl<T> SessionAdapter for T where
    T: SessionStore
        + UserDirectory
        + ChallengeStore
        + HealthCheck
        + DebugDump
        + Send
        + Sync
        + 'static
{
}

const HOUR: Duration = Duration::from_hours(1);
const HALF_HOUR: Duration = Duration::from_mins(30);

/// A deterministic identity for `subject`.
#[must_use]
pub fn identity(subject: &str) -> Identity {
    let mut claims = serde_json::Map::new();
    claims.insert("sub".into(), json!(subject));
    claims.insert("roles".into(), json!(["user"]));
    Identity {
        subject: subject.to_owned(),
        issuer: "https://idp.test".to_owned(),
        email: Some(format!("{subject}@example.test")),
        display_name: Some(subject.to_owned()),
        roles: BTreeSet::from([Role::User]),
        claims,
        memberships: mbr_auth_core::Memberships::default(),
    }
}

/// A session for `subject` created at `now`, plus the plaintext token it was derived from.
#[must_use]
pub fn session(subject: &str, now: SystemTime, seed: u64) -> (SecretString, Session) {
    let rng = FakeRandom::from_seed(seed);
    let token = random_token(&rng);
    let identity = identity(subject);
    let session = Session {
        token_hash: TokenHash::of(&token),
        user_id: identity.user_id(),
        identity,
        provider: "fake".to_owned(),
        scope: SessionScope::Full,
        created_at: now,
        last_seen: now,
        expires_at: now + 8 * HOUR,
        idle_expires_at: now + HALF_HOUR,
        authz_epoch: 0,
        refresh_token: Some(SecretString::from(format!("refresh-{seed}"))),
    };
    (token, session)
}

/// A challenge of `kind` expiring five minutes after `now`.
#[must_use]
pub fn challenge(id: &str, kind: ChallengeKind, now: SystemTime) -> Challenge {
    Challenge {
        id: id.to_owned(),
        kind,
        user_id: None,
        payload: json!({ "state": id }),
        created_at: now,
        expires_at: now + Duration::from_mins(5),
    }
}

fn unwrap<T>(r: Result<T, StoreError>) -> T {
    r.unwrap_or_else(|e| panic!("store error: {e:?}"))
}

/// S1.
pub async fn roundtrip<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (_, s) = session("alice", clock.now(), 1);
    unwrap(SessionStore::insert(store, &s).await);
    let found =
        unwrap(SessionStore::find(store, &s.token_hash).await).expect("inserted session is found");
    assert_eq!(
        found, s,
        "every field round-trips, including refresh_token and claims"
    );
    assert_eq!(
        found
            .refresh_token
            .as_ref()
            .map(secrecy::ExposeSecret::expose_secret),
        Some("refresh-1")
    );
    assert_eq!(found.identity.claims["roles"], json!(["user"]));
}

/// S2.
pub async fn insert_conflict<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (_, s) = session("alice", clock.now(), 1);
    unwrap(SessionStore::insert(store, &s).await);
    let mut dup = s.clone();
    "other".clone_into(&mut dup.provider);
    assert!(
        matches!(
            SessionStore::insert(store, &dup).await,
            Err(StoreError::Conflict)
        ),
        "duplicate token_hash is a Conflict"
    );
    let found =
        unwrap(SessionStore::find(store, &s.token_hash).await).expect("original still present");
    assert_eq!(found.provider, "fake", "original row unchanged");
}

/// S3.
pub async fn find_missing<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    assert!(
        unwrap(SessionStore::find(store, &TokenHash::of_str("nope")).await).is_none(),
        "unknown hash → Ok(None)"
    );
}

/// S4.
pub async fn touch_updates_only_idle_fields<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (_, s) = session("alice", clock.now(), 1);
    unwrap(SessionStore::insert(store, &s).await);
    clock.advance(Duration::from_mins(2));
    let now = clock.now();
    let idle_until = now + HALF_HOUR;
    unwrap(store.touch(&s.token_hash, now, idle_until).await);
    let found = unwrap(SessionStore::find(store, &s.token_hash).await).expect("session present");
    assert_eq!(found.last_seen, now);
    assert_eq!(found.idle_expires_at, idle_until);
    let mut expected = s;
    expected.last_seen = now;
    expected.idle_expires_at = idle_until;
    assert_eq!(found, expected, "nothing else changed");
}

/// S5.
pub async fn remove_returns_session<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (_, s) = session("alice", clock.now(), 1);
    unwrap(SessionStore::insert(store, &s).await);
    assert_eq!(
        unwrap(SessionStore::remove(store, &s.token_hash).await),
        Some(s.clone())
    );
    assert_eq!(
        unwrap(SessionStore::remove(store, &s.token_hash).await),
        None
    );
    assert!(unwrap(SessionStore::find(store, &s.token_hash).await).is_none());
}

/// S6.
pub async fn sessions_for_user_ordered<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let t0 = clock.now();
    let (_, a1) = session("alice", t0 + Duration::from_secs(20), 1);
    let (_, a2) = session("alice", t0, 2);
    let (_, a3) = session("alice", t0 + Duration::from_secs(10), 3);
    let (_, b1) = session("bob", t0, 4);
    for s in [&a1, &a2, &a3, &b1] {
        unwrap(SessionStore::insert(store, s).await);
    }
    let alice = unwrap(store.sessions_for_user(&a1.user_id).await);
    let hashes: Vec<_> = alice.iter().map(|s| s.token_hash.clone()).collect();
    assert_eq!(
        hashes,
        vec![a2.token_hash, a3.token_hash, a1.token_hash],
        "created_at ascending, only alice"
    );
}

/// S7.
pub async fn remove_for_user<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let (_, a1) = session("alice", now, 1);
    let (_, a2) = session("alice", now + Duration::from_secs(1), 2);
    let (_, b1) = session("bob", now, 3);
    for s in [&a1, &a2, &b1] {
        unwrap(SessionStore::insert(store, s).await);
    }
    let removed = unwrap(store.remove_for_user(&a1.user_id).await);
    let mut got: Vec<_> = removed.into_iter().map(|s| s.token_hash).collect();
    got.sort();
    let mut want = vec![a1.token_hash.clone(), a2.token_hash.clone()];
    want.sort();
    assert_eq!(got, want);
    assert!(unwrap(SessionStore::find(store, &a1.token_hash).await).is_none());
    assert!(
        unwrap(SessionStore::find(store, &b1.token_hash).await).is_some(),
        "bob untouched"
    );
    assert_eq!(
        unwrap(store.remove_for_user(&a1.user_id).await),
        [] as [Session; 0]
    );
}

/// S8.
pub async fn sweep_deletes_expired_only<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let (_, live) = session("alice", now, 1);
    let (_, mut abs) = session("alice", now, 2);
    abs.expires_at = now + Duration::from_secs(10);
    let (_, mut idle) = session("bob", now, 3);
    idle.idle_expires_at = now + Duration::from_secs(10);
    for s in [&live, &abs, &idle] {
        unwrap(SessionStore::insert(store, s).await);
    }
    assert_eq!(
        unwrap(SessionStore::sweep(store, now).await),
        0,
        "nothing expired yet"
    );
    let later = now + Duration::from_secs(10);
    assert_eq!(
        unwrap(SessionStore::sweep(store, later).await),
        2,
        "`<= now` counts as expired"
    );
    assert!(unwrap(SessionStore::find(store, &live.token_hash).await).is_some());
    assert!(unwrap(SessionStore::find(store, &abs.token_hash).await).is_none());
    assert!(unwrap(SessionStore::find(store, &idle.token_hash).await).is_none());
}

/// S9.
pub async fn epoch_bump<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    let user = identity("alice").user_id();
    assert_eq!(unwrap(store.authz_epoch(&user).await), 0);
    assert_eq!(unwrap(store.bump_authz_epoch(&user).await), 1);
    assert_eq!(unwrap(store.bump_authz_epoch(&user).await), 2);
    assert_eq!(unwrap(store.authz_epoch(&user).await), 2);
    assert_eq!(
        unwrap(store.authz_epoch(&identity("bob").user_id()).await),
        0,
        "epochs are per user"
    );
}

/// S10.
pub async fn no_plaintext_token<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (token, s) = session("alice", clock.now(), 1);
    unwrap(SessionStore::insert(store, &s).await);
    let dump = store.debug_dump().await;
    assert!(
        dump.contains(s.token_hash.as_str()),
        "dump should show the hash: {dump}"
    );
    assert!(
        !dump.contains(token.expose_secret()),
        "dump must not contain the plaintext token"
    );
}

/// S11.
pub async fn concurrent_inserts<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let sessions: Vec<Session> = (0..32)
        .map(|i| session("alice", now + Duration::from_secs(i), 100 + i).1)
        .collect();
    let results =
        futures::future::join_all(sessions.iter().map(|s| SessionStore::insert(store, s))).await;
    for r in results {
        unwrap(r);
    }
    let all = unwrap(store.sessions_for_user(&sessions[0].user_id).await);
    assert_eq!(all.len(), 32);
}

/// S12.
pub async fn epoch_read_in_insert_txn<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let (_, mut s) = session("alice", clock.now(), 1);
    unwrap(store.bump_authz_epoch(&s.user_id).await);
    unwrap(store.bump_authz_epoch(&s.user_id).await);
    s.authz_epoch = unwrap(store.authz_epoch(&s.user_id).await);
    unwrap(SessionStore::insert(store, &s).await);
    let found = unwrap(SessionStore::find(store, &s.token_hash).await).expect("present");
    assert_eq!(found.authz_epoch, 2, "insert saw the committed bumps");
}

/// U1.
pub async fn user_upsert_replace<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    let mut id = identity("alice");
    unwrap(store.upsert(&id).await);
    assert_eq!(
        unwrap(UserDirectory::find(store, &id.user_id()).await),
        Some(id.clone())
    );
    id.roles.insert(Role::Admin);
    id.display_name = Some("Alice A.".to_owned());
    unwrap(store.upsert(&id).await);
    let found = unwrap(UserDirectory::find(store, &id.user_id()).await).expect("present");
    assert_eq!(found, id, "second upsert replaces roles and name");
}

/// U2.
pub async fn user_find_missing<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    assert_eq!(
        unwrap(UserDirectory::find(store, &identity("ghost").user_id()).await),
        None
    );
}

/// U3 (016): `assign` replaces the assigned set, `upsert` keeps it, `remove` drops it, and an
/// unknown user has none.
pub async fn user_assigned_memberships<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    use mbr_auth_core::{GroupPath, Memberships, ScopedRole};
    let id = identity("alice");
    let user = id.user_id();
    let ghost = identity("ghost").user_id();
    let mut m = Memberships::default();
    m.roles.insert(ScopedRole::resource("keel", "deploy"));
    m.groups
        .insert(GroupPath::parse("/ops/oncall").expect("valid path"));

    unwrap(store.upsert(&id).await);
    assert!(unwrap(store.assigned(&user).await).is_empty());
    unwrap(store.assign(&user, &m).await);
    assert_eq!(unwrap(store.assigned(&user).await), m);
    unwrap(store.upsert(&id).await);
    assert_eq!(unwrap(store.assigned(&user).await), m, "upsert keeps it");
    unwrap(store.assign(&user, &Memberships::default()).await);
    assert!(unwrap(store.assigned(&user).await).is_empty(), "replaced");
    unwrap(store.assign(&user, &m).await);
    assert!(unwrap(UserDirectory::remove(store, &user).await));
    unwrap(store.upsert(&id).await);
    assert!(
        unwrap(store.assigned(&user).await).is_empty(),
        "remove dropped it"
    );
    unwrap(store.assign(&ghost, &m).await);
    assert!(
        unwrap(store.assigned(&ghost).await).is_empty(),
        "unknown user"
    );
}

/// C1.
pub async fn challenge_single_use<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let c = challenge("c1", ChallengeKind::OidcLogin, now);
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(store.take("c1", ChallengeKind::OidcLogin, now).await),
        Some(c)
    );
    assert_eq!(
        unwrap(store.take("c1", ChallengeKind::OidcLogin, now).await),
        None
    );
}

/// C2.
pub async fn challenge_kind_mismatch_keeps_row<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let c = challenge("c2", ChallengeKind::PasskeyRegister, now);
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(store.take("c2", ChallengeKind::PasskeyLogin, now).await),
        None
    );
    assert_eq!(
        unwrap(store.take("c2", ChallengeKind::PasskeyRegister, now).await),
        Some(c),
        "row survived the mismatched take"
    );
}

/// C3.
pub async fn challenge_expired_is_deleted<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let c = challenge("c3", ChallengeKind::OidcLogin, now);
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(
            store
                .take("c3", ChallengeKind::OidcLogin, c.expires_at)
                .await
        ),
        None,
        "now >= expires_at is expired"
    );
    // The row was deleted, so a re-insert is not a conflict.
    unwrap(ChallengeStore::insert(store, &c).await);
}

/// C4.
pub async fn challenge_conflict<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let c = challenge("c4", ChallengeKind::OidcLogin, clock.now());
    unwrap(ChallengeStore::insert(store, &c).await);
    assert!(matches!(
        ChallengeStore::insert(store, &c).await,
        Err(StoreError::Conflict)
    ));
}

/// C5.
pub async fn challenge_sweep<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let old = challenge("old", ChallengeKind::OidcLogin, now);
    let mut fresh = challenge("fresh", ChallengeKind::OidcLogin, now);
    fresh.expires_at = now + HOUR;
    unwrap(ChallengeStore::insert(store, &old).await);
    unwrap(ChallengeStore::insert(store, &fresh).await);
    assert_eq!(
        unwrap(ChallengeStore::sweep(store, old.expires_at).await),
        1
    );
    assert_eq!(
        unwrap(store.take("fresh", ChallengeKind::OidcLogin, now).await),
        Some(fresh)
    );
}

/// C6.
pub async fn challenge_payload_roundtrip<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let mut c = challenge("c6", ChallengeKind::PasskeyRegister, now);
    c.user_id = Some(identity("alice").user_id());
    c.payload = json!({
        "nested": { "deep": { "list": [1, 2, { "x": null }] } },
        "big": "x".repeat(8 * 1024),
        "unicode": "héllo ✓",
    });
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(store.take("c6", ChallengeKind::PasskeyRegister, now).await),
        Some(c)
    );
}

/// C7 (016): `peek` follows `take`'s rules but leaves a live row in place.
pub async fn challenge_peek_keeps_row<S: SessionAdapter>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let c = challenge("c7", ChallengeKind::OidcLogin, now);
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(store.peek("c7", ChallengeKind::OidcLogin, now).await),
        Some(c.clone())
    );
    assert_eq!(
        unwrap(store.peek("c7", ChallengeKind::PasskeyLogin, now).await),
        None,
        "wrong kind"
    );
    assert_eq!(
        unwrap(store.take("c7", ChallengeKind::OidcLogin, now).await),
        Some(c.clone()),
        "peek did not consume"
    );
    assert_eq!(
        unwrap(store.peek("c7", ChallengeKind::OidcLogin, now).await),
        None
    );
    unwrap(ChallengeStore::insert(store, &c).await);
    assert_eq!(
        unwrap(
            store
                .peek("c7", ChallengeKind::OidcLogin, c.expires_at)
                .await
        ),
        None,
        "expired"
    );
}

/// H1.
pub async fn health_up<S: SessionAdapter>(store: &S, _clock: &FakeClock) {
    mbr_health::testkit::assert_check_contract(store).await;
    assert!(
        store.name().starts_with("auth-store-"),
        "name is auth-store-<kind>, got {}",
        store.name()
    );
    assert_eq!(store.check().await, Status::Up);
}

/// Generate the session-store conformance suite as `mod $name`.
///
/// ```ignore
/// mbr_auth_testkit::session_store_conformance!(memory, async { MemoryAuthStore::default() });
/// ```
#[macro_export]
macro_rules! session_store_conformance {
    ($name:ident, $factory:expr) => {
        mod $name {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__session_store_tests! {
                $factory;
                roundtrip, insert_conflict, find_missing, touch_updates_only_idle_fields,
                remove_returns_session, sessions_for_user_ordered, remove_for_user,
                sweep_deletes_expired_only, epoch_bump, no_plaintext_token, concurrent_inserts,
                epoch_read_in_insert_txn, user_upsert_replace, user_find_missing, user_assigned_memberships,
                challenge_single_use, challenge_kind_mismatch_keeps_row,
                challenge_expired_is_deleted, challenge_conflict, challenge_sweep,
                challenge_payload_roundtrip, challenge_peek_keeps_row, health_up
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __session_store_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $test() {
                let clock = $crate::FakeClock::new(
                    ::std::time::UNIX_EPOCH + ::std::time::Duration::from_secs(1_700_000_000),
                );
                let store = $crate::__ready!(($factory).await);
                $crate::conformance::session_store::$test(&store, &clock).await;
            }
        )+
    };
}
