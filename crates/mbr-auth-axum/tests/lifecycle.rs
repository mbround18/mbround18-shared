//! T060: `AuthState::finish` starts the sweeper for sessions and challenges; `shutdown` stops it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mbr_auth_axum::AuthState;
use mbr_auth_core::{
    Challenge, ChallengeKind, ChallengeStore, MemoryAuthStore, SessionPolicy, SessionScope,
    SessionStore as _,
};
use mbr_auth_testkit::{FakeClock, FakeProvider};
use mbr_testkit::Clock as _;
use url::Url;

fn state(clock: &Arc<FakeClock>, store: &MemoryAuthStore) -> AuthState {
    let fake = FakeProvider::new(Url::parse(common::ISSUER).unwrap(), clock.clone());
    AuthState::builder(Url::parse(common::ORIGIN).unwrap())
        .provider(fake)
        .store(store.clone())
        .clock(clock.clone())
        .policy(SessionPolicy::default().sweep_interval(Duration::from_secs(10)))
        .finish()
        .expect("auth state")
}

fn challenge(id: &str, now: SystemTime) -> Challenge {
    Challenge {
        id: id.to_owned(),
        kind: ChallengeKind::OidcLogin,
        user_id: None,
        payload: serde_json::json!({}),
        created_at: now,
        expires_at: now + Duration::from_mins(10),
    }
}

#[tokio::test(start_paused = true)]
async fn finish_starts_a_sweeper_for_sessions_and_challenges() {
    let clock = Arc::new(FakeClock::new(
        SystemTime::UNIX_EPOCH + Duration::from_hours(24),
    ));
    let store = MemoryAuthStore::new();
    let auth = state(&clock, &store);

    let (_, session) = auth
        .sessions
        .issue_identity(common::identity("alice"), None, "fake", SessionScope::Full)
        .await
        .unwrap();
    ChallengeStore::insert(&store, &challenge("c1", clock.now()))
        .await
        .unwrap();

    // Nothing expired yet: the first tick is a no-op.
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(store.find(&session.token_hash).await.unwrap().is_some());

    clock.advance(Duration::from_hours(9));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(
        store.find(&session.token_hash).await.unwrap().is_none(),
        "expired session swept"
    );
    assert_eq!(
        ChallengeStore::sweep(&store, clock.now()).await.unwrap(),
        0,
        "the expired challenge was already swept"
    );
    auth.shutdown();
}

#[tokio::test(start_paused = true)]
async fn shutdown_stops_the_sweeper_and_is_idempotent() {
    let clock = Arc::new(FakeClock::new(
        SystemTime::UNIX_EPOCH + Duration::from_hours(24),
    ));
    let store = MemoryAuthStore::new();
    let auth = state(&clock, &store);
    let (_, session) = auth
        .sessions
        .issue_identity(common::identity("bob"), None, "fake", SessionScope::Full)
        .await
        .unwrap();

    auth.shutdown();
    auth.shutdown();
    clock.advance(Duration::from_hours(9));
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(
        store.find(&session.token_hash).await.unwrap().is_some(),
        "no sweeper after shutdown"
    );
    // Operators can still sweep by hand.
    assert_eq!(auth.sessions.sweep_once().await.unwrap(), 1);
}
