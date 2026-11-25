//! `SessionManager` lifecycle against `MemoryAuthStore` with fake time and randomness.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use mbr_auth_core::session::{
    EndReason, SessionEvent, SessionManager, SessionPolicy, SessionScope, SessionStore as _,
};
use mbr_auth_core::{AuthError, Identity, MemoryAuthStore, Role, TokenHash, VerifiedIdentity};
use mbr_testkit::{FakeClock, FakeRandom};
use secrecy::SecretString;

fn identity(subject: &str) -> Identity {
    Identity {
        subject: subject.to_owned(),
        issuer: "https://idp.test".to_owned(),
        email: Some(format!("{subject}@example.test")),
        display_name: Some(subject.to_owned()),
        roles: BTreeSet::from([Role::User]),
        claims: serde_json::Map::new(),
        memberships: mbr_auth_core::Memberships::default(),
    }
}

fn verified(subject: &str) -> VerifiedIdentity {
    VerifiedIdentity {
        identity: identity(subject),
        id_token: None,
        access_token: SecretString::from("access-secret"),
        refresh_token: Some(SecretString::from("refresh-secret")),
        expires_at: None,
    }
}

type Mgr = SessionManager<MemoryAuthStore>;

fn manager(policy: SessionPolicy) -> (Arc<Mgr>, FakeClock, MemoryAuthStore) {
    let clock = FakeClock::epoch();
    let store = MemoryAuthStore::new();
    let mgr = SessionManager::new(
        store.clone(),
        policy,
        Arc::new(clock.clone()),
        Arc::new(FakeRandom::from_seed(42)),
    );
    (Arc::new(mgr), clock, store)
}

#[tokio::test]
async fn issue_then_resolve() {
    let (mgr, clock, _) = manager(SessionPolicy::default());
    let mut events = mgr.subscribe();
    let (token, session) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    assert_eq!(session.token_hash, TokenHash::of(&token));
    assert_eq!(session.user_id.as_str(), "https://idp.test#alice");
    assert_eq!(
        session.expires_at,
        clock.now_std() + Duration::from_hours(8)
    );
    assert_eq!(
        session.idle_expires_at,
        clock.now_std() + Duration::from_mins(30)
    );
    assert_eq!(session.authz_epoch, 0);
    assert!(session.refresh_token.is_some());
    assert_eq!(
        events.try_recv().unwrap(),
        SessionEvent::Issued {
            user_id: session.user_id.clone(),
            scope: SessionScope::Full
        }
    );

    let resolved = mgr.resolve(&token).await.unwrap().unwrap();
    assert_eq!(resolved, session);
    assert!(
        mgr.resolve(&SecretString::from("nope"))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(resolved.csrf_token(), session.token_hash.csrf_token());
}

#[tokio::test]
async fn touch_is_throttled() {
    let (mgr, clock, store) = manager(SessionPolicy::default());
    let (token, s0) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();

    clock.advance(Duration::from_secs(30));
    let s1 = mgr.resolve(&token).await.unwrap().unwrap();
    assert_eq!(s1.last_seen, s0.last_seen, "under granularity: no touch");

    clock.advance(Duration::from_secs(31));
    let s2 = mgr.resolve(&token).await.unwrap().unwrap();
    assert_eq!(s2.last_seen, clock.now_std());
    assert_eq!(
        s2.idle_expires_at,
        clock.now_std() + Duration::from_mins(30)
    );
    let stored = store.find(&s0.token_hash).await.unwrap().unwrap();
    assert_eq!(stored.last_seen, s2.last_seen);
    assert_eq!(
        stored.expires_at, s0.expires_at,
        "absolute expiry untouched"
    );
}

#[tokio::test]
async fn idle_expiry_ends_session() {
    let (mgr, clock, store) = manager(SessionPolicy::default());
    let mut events = mgr.subscribe();
    let (token, s) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let _ = events.try_recv();
    clock.advance(Duration::from_mins(30));
    assert!(mgr.resolve(&token).await.unwrap().is_none());
    assert!(store.find(&s.token_hash).await.unwrap().is_none());
    assert_eq!(
        events.try_recv().unwrap(),
        SessionEvent::Ended {
            user_id: s.user_id,
            reason: EndReason::IdleExpiry
        }
    );
}

#[tokio::test]
async fn absolute_expiry_wins_over_idle() {
    let policy = SessionPolicy::default().idle(Duration::from_mins(10));
    let (mgr, clock, _) = manager(policy);
    let mut events = mgr.subscribe();
    let (token, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let _ = events.try_recv();
    // Keep it alive by touching every 5 minutes until past the absolute limit.
    for _ in 0..95 {
        clock.advance(Duration::from_mins(5));
        assert!(mgr.resolve(&token).await.unwrap().is_some());
    }
    clock.advance(Duration::from_mins(5));
    assert!(mgr.resolve(&token).await.unwrap().is_none());
    assert!(matches!(
        events.try_recv().unwrap(),
        SessionEvent::Ended {
            reason: EndReason::AbsoluteExpiry,
            ..
        }
    ));
}

#[tokio::test]
async fn epoch_bump_invalidates_but_keeps_until_resolve() {
    let (mgr, _, store) = manager(SessionPolicy::default());
    let (token, s) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    assert_eq!(mgr.bump_authz_epoch(&s.user_id).await.unwrap(), 1);
    assert!(store.find(&s.token_hash).await.unwrap().is_some(), "lazy");
    let mut events = mgr.subscribe();
    assert!(mgr.resolve(&token).await.unwrap().is_none());
    assert!(store.find(&s.token_hash).await.unwrap().is_none());
    assert!(matches!(
        events.try_recv().unwrap(),
        SessionEvent::Ended {
            reason: EndReason::EpochBumped,
            ..
        }
    ));
    // A new session after the bump carries the new epoch.
    let (_, s2) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    assert_eq!(s2.authz_epoch, 1);
}

#[tokio::test]
async fn eviction_beyond_cap_oldest_first() {
    let policy = SessionPolicy::default().max_sessions_per_user(2);
    let (mgr, clock, store) = manager(policy);
    let mut events = mgr.subscribe();
    let (t1, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    clock.advance(Duration::from_secs(1));
    let (t2, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    clock.advance(Duration::from_secs(1));
    let (_, other) = mgr
        .issue(verified("bob"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    clock.advance(Duration::from_secs(1));
    let (t3, s3) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();

    assert!(mgr.resolve(&t1).await.unwrap().is_none(), "oldest evicted");
    assert!(mgr.resolve(&t2).await.unwrap().is_some());
    assert!(mgr.resolve(&t3).await.unwrap().is_some());
    assert_eq!(
        store.sessions_for_user(&other.user_id).await.unwrap().len(),
        1,
        "bob untouched"
    );

    let mut seen = Vec::new();
    while let Ok(e) = events.try_recv() {
        seen.push(e);
    }
    assert!(seen.contains(&SessionEvent::Ended {
        user_id: s3.user_id.clone(),
        reason: EndReason::Evicted
    }));
    assert_eq!(
        seen.iter()
            .filter(|e| matches!(e, SessionEvent::Ended { .. }))
            .count(),
        1
    );
}

#[tokio::test]
async fn end_and_end_all() {
    let (mgr, _, _) = manager(SessionPolicy::default());
    let (t1, s1) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let (t2, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let (t3, _) = mgr
        .issue(verified("bob"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let mut events = mgr.subscribe();

    assert!(
        mgr.end(&s1.token_hash, EndReason::Logout)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        mgr.end(&s1.token_hash, EndReason::Logout)
            .await
            .unwrap()
            .is_none()
    );
    assert!(mgr.resolve(&t1).await.unwrap().is_none());
    assert_eq!(
        mgr.end_all(&s1.user_id, EndReason::Revoked).await.unwrap(),
        1
    );
    assert!(mgr.resolve(&t2).await.unwrap().is_none());
    assert!(mgr.resolve(&t3).await.unwrap().is_some());

    let reasons: Vec<EndReason> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|e| match e {
            SessionEvent::Ended { reason, .. } => Some(reason),
            _ => None,
        })
        .collect();
    assert_eq!(reasons, [EndReason::Logout, EndReason::Revoked]);
}

#[tokio::test]
async fn rotate_replaces_token_only() {
    let (mgr, _, _) = manager(SessionPolicy::default());
    let (t1, s1) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let (t2, s2) = mgr.rotate(&s1.token_hash).await.unwrap();
    assert_ne!(s1.token_hash, s2.token_hash);
    assert_eq!(s2.token_hash, TokenHash::of(&t2));
    assert_eq!(s2.created_at, s1.created_at);
    assert_eq!(s2.authz_epoch, s1.authz_epoch);
    assert!(mgr.resolve(&t1).await.unwrap().is_none());
    assert!(mgr.resolve(&t2).await.unwrap().is_some());
    assert!(matches!(
        mgr.rotate(&s1.token_hash).await,
        Err(AuthError::Unauthenticated)
    ));
}

#[tokio::test]
async fn credential_management_scope_is_short() {
    let (mgr, clock, _) = manager(SessionPolicy::default());
    let (token, s) = mgr
        .issue_identity(
            identity("alice"),
            None,
            "recovery",
            SessionScope::CredentialManagement,
        )
        .await
        .unwrap();
    assert_eq!(s.scope, SessionScope::CredentialManagement);
    assert_eq!(s.expires_at, clock.now_std() + Duration::from_mins(15));
    assert_eq!(s.idle_expires_at, s.expires_at);
    clock.advance(Duration::from_mins(10));
    let s1 = mgr.resolve(&token).await.unwrap().unwrap();
    assert_eq!(
        s1.idle_expires_at, s.expires_at,
        "touch never extends past the absolute limit"
    );
    clock.advance(Duration::from_mins(5));
    assert!(mgr.resolve(&token).await.unwrap().is_none());
}

#[tokio::test]
async fn sweep_once_counts() {
    let (mgr, clock, _) = manager(SessionPolicy::default());
    let _ = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let _ = mgr
        .issue(verified("bob"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    assert_eq!(mgr.sweep_once().await.unwrap(), 0);
    clock.advance(Duration::from_mins(30));
    assert_eq!(mgr.sweep_once().await.unwrap(), 2);
}

#[tokio::test(start_paused = true)]
async fn sweeper_runs_on_interval() {
    let policy = SessionPolicy::default().sweep_interval(Duration::from_secs(10));
    let (mgr, clock, store) = manager(policy);
    let (_, s) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let handle = tokio::spawn(Arc::clone(&mgr).sweeper());
    clock.advance(Duration::from_mins(30));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(store.find(&s.token_hash).await.unwrap().is_none());
    handle.abort();
}

#[test]
fn session_debug_redacts_refresh_token() {
    let s = mbr_auth_core::Session {
        token_hash: TokenHash::of(&SecretString::from("t")),
        user_id: identity("alice").user_id(),
        identity: identity("alice"),
        provider: "oidc".into(),
        scope: SessionScope::Full,
        created_at: std::time::UNIX_EPOCH,
        last_seen: std::time::UNIX_EPOCH,
        expires_at: std::time::UNIX_EPOCH,
        idle_expires_at: std::time::UNIX_EPOCH,
        authz_epoch: 0,
        refresh_token: Some(SecretString::from("refresh-secret")),
    };
    let dbg = format!("{s:?}");
    assert!(!dbg.contains("refresh-secret"), "{dbg}");
    assert!(dbg.contains("[REDACTED]"));
}

/// `FakeClock::now` via the `Clock` trait, for the asserts above.
trait NowStd {
    fn now_std(&self) -> std::time::SystemTime;
}
impl NowStd for FakeClock {
    fn now_std(&self) -> std::time::SystemTime {
        mbr_testkit::Clock::now(self)
    }
}

/// T060: one subscriber sees every end reason the manager can produce. `Swept` is the exception:
/// the sweeper deletes by predicate and cannot attribute rows to users, so it only logs a count.
#[tokio::test]
async fn every_end_reason_is_broadcast() {
    let policy = SessionPolicy::default().max_sessions_per_user(1);
    let (mgr, clock, _) = manager(policy);
    let mut events = mgr.subscribe();

    // Logout.
    let (_, s) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    mgr.end(&s.token_hash, EndReason::Logout).await.unwrap();
    // Idle expiry.
    let (t, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    clock.advance(Duration::from_mins(31));
    assert!(mgr.resolve(&t).await.unwrap().is_none());
    // Absolute expiry: keep touching so idle never fires.
    let (t, _) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    for _ in 0..16 {
        clock.advance(Duration::from_mins(29));
        assert!(mgr.resolve(&t).await.unwrap().is_some());
    }
    clock.advance(Duration::from_mins(29));
    assert!(mgr.resolve(&t).await.unwrap().is_none());
    // Epoch bump.
    let (t, s) = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    mgr.bump_authz_epoch(&s.user_id).await.unwrap();
    assert!(mgr.resolve(&t).await.unwrap().is_none());
    // Eviction: the cap is 1, so a second issue evicts the first.
    let _ = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    let _ = mgr
        .issue(verified("alice"), "oidc", SessionScope::Full)
        .await
        .unwrap();
    // Revoked.
    mgr.end_all(&s.user_id, EndReason::Revoked).await.unwrap();

    let reasons: Vec<EndReason> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|e| match e {
            SessionEvent::Ended { user_id, reason } => {
                assert_eq!(user_id, s.user_id);
                Some(reason)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        reasons,
        [
            EndReason::Logout,
            EndReason::IdleExpiry,
            EndReason::AbsoluteExpiry,
            EndReason::EpochBumped,
            EndReason::Evicted,
            EndReason::Revoked,
        ]
    );
    for reason in reasons {
        assert_eq!(
            serde_json::to_value(reason).unwrap(),
            serde_json::Value::String(reason.as_str().to_owned())
        );
    }
}
