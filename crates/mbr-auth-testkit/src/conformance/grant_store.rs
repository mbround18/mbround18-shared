//! `GrantStore` conformance (spec 033): what every store must do, including the two races
//! (one code, one refresh token) that must have exactly one winner.

use std::time::{Duration, SystemTime};

use mbr_auth_core::TokenHash;
use mbr_auth_server::{
    AuthorizationRequest, Client, ClientKind, Code, CodeTake, EndReason, Grant, GrantStore,
    Rotation, ScopeSet, SweepPolicy, TokenKind, TokenRecord,
};
use mbr_testkit::{Clock, FakeClock};
use url::Url;

fn url(s: &str) -> Url {
    Url::parse(s).expect("test URL")
}

fn ok<T, E: std::fmt::Debug>(r: Result<T, E>) -> T {
    r.unwrap_or_else(|e| panic!("store call failed: {e:?}"))
}

fn scopes(text: &str) -> ScopeSet {
    ScopeSet::parse(text).expect("test scopes")
}

/// A dynamic client.
#[must_use]
pub fn client(id: &str, at: SystemTime) -> Client {
    Client {
        id: id.to_owned(),
        name: format!("{id} app"),
        redirect_uris: vec![url("http://localhost/cb")],
        kind: ClientKind::Dynamic,
        created_at: at,
    }
}

/// A grant and its code.
#[must_use]
pub fn grant(id: &str, subject: &str, client: &str, at: SystemTime) -> (Grant, Code) {
    let grant = Grant {
        id: id.to_owned(),
        subject: subject.to_owned(),
        client_id: client.to_owned(),
        scopes: scopes("lore:read lore:write"),
        resource: url("https://svc.test/mcp"),
        extra: serde_json::json!({ "tenant": 7 }),
        created_at: at,
        last_used_at: at,
        ended_at: None,
        end_reason: None,
    };
    let code = Code {
        hash: TokenHash::of_str(&format!("mac_{id}")),
        grant_id: id.to_owned(),
        client_id: client.to_owned(),
        redirect_uri: url("http://localhost:5555/cb"),
        resource: grant.resource.clone(),
        code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_owned(),
        expires_at: at + Duration::from_secs(60),
        consumed_at: None,
    };
    (grant, code)
}

/// An access and a refresh token for `grant`.
#[must_use]
pub fn tokens(grant: &str, tag: &str, at: SystemTime) -> (TokenRecord, TokenRecord) {
    (
        TokenRecord {
            hash: TokenHash::of_str(&format!("mat_{grant}_{tag}")),
            kind: TokenKind::Access,
            grant_id: grant.to_owned(),
            scopes: scopes("lore:read lore:write"),
            expires_at: Some(at + Duration::from_secs(3600)),
            rotated_at: None,
        },
        TokenRecord {
            hash: TokenHash::of_str(&format!("mrt_{grant}_{tag}")),
            kind: TokenKind::Refresh,
            grant_id: grant.to_owned(),
            scopes: scopes("lore:read lore:write"),
            expires_at: None,
            rotated_at: None,
        },
    )
}

fn request(id: &str, at: SystemTime) -> AuthorizationRequest {
    AuthorizationRequest {
        id: id.to_owned(),
        client_id: "c1".to_owned(),
        redirect_uri: url("http://localhost:5555/cb"),
        scopes: scopes("lore:read"),
        resource: url("https://svc.test/mcp"),
        code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_owned(),
        state: Some("xyz".to_owned()),
        expires_at: at + Duration::from_secs(600),
    }
}

async fn seeded<S: GrantStore>(
    store: &S,
    clock: &FakeClock,
    id: &str,
) -> (TokenRecord, TokenRecord) {
    let now = clock.now();
    ok(store.put_client(&client("c1", now)).await);
    let (g, c) = grant(id, "alice", "c1", now);
    ok(store.create_grant(&g, &c).await);
    let (a, r) = tokens(id, "1", now);
    ok(store.issue(&a, &r).await);
    (a, r)
}

const fn policy() -> SweepPolicy {
    SweepPolicy {
        idle_limit: Duration::from_hours(2160),
        max_lifetime: None,
        unused_client_after: Duration::from_hours(24),
        keep_ended: Duration::from_hours(720),
    }
}

/// Clients round-trip and replace.
pub async fn client_roundtrip<S: GrantStore>(store: &S, clock: &FakeClock) {
    let c = client("c1", clock.now());
    ok(store.put_client(&c).await);
    assert_eq!(ok(store.client("c1").await), Some(c.clone()));
    let mut renamed = c;
    "Renamed".clone_into(&mut renamed.name);
    ok(store.put_client(&renamed).await);
    assert_eq!(
        ok(store.client("c1").await).map(|c| c.name),
        Some("Renamed".to_owned())
    );
    assert_eq!(ok(store.client("missing").await), None);
}

/// A pending request is taken once; peeking leaves it.
pub async fn request_taken_once<S: GrantStore>(store: &S, clock: &FakeClock) {
    let r = request("r1", clock.now());
    ok(store.put_request(&r).await);
    assert!(
        store.put_request(&r).await.is_err(),
        "a duplicate request ID is refused"
    );
    assert_eq!(ok(store.peek_request("r1").await), Some(r.clone()));
    assert_eq!(ok(store.take_request("r1").await), Some(r));
    assert_eq!(
        ok(store.take_request("r1").await),
        None,
        "second take finds nothing"
    );
    assert_eq!(ok(store.peek_request("r1").await), None);
}

/// A code is fresh once, then reports the grant it started.
pub async fn code_taken_once<S: GrantStore>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let (g, c) = grant("g1", "alice", "c1", now);
    ok(store.create_grant(&g, &c).await);
    assert_eq!(ok(store.grant("g1").await), Some(g));
    match ok(store.take_code(&c.hash, now).await) {
        CodeTake::Fresh(code) => {
            assert_eq!(code.grant_id, "g1");
            assert_eq!(code.consumed_at, Some(now));
        }
        other => panic!("first take must be fresh, got {other:?}"),
    }
    assert_eq!(
        ok(store.take_code(&c.hash, now).await),
        CodeTake::Consumed {
            grant_id: "g1".to_owned()
        }
    );
    assert_eq!(
        ok(store.take_code(&TokenHash::of_str("mac_nope"), now).await),
        CodeTake::Unknown
    );
}

/// Issued tokens are found by hash; refresh tokens are not access tokens.
pub async fn issue_and_find<S: GrantStore>(store: &S, clock: &FakeClock) {
    let (a, r) = seeded(store, clock, "g1").await;
    let (found, g) = ok(store.access(&a.hash).await).expect("access token found");
    assert_eq!(found, a);
    assert_eq!(g.id, "g1");
    assert_eq!(g.extra, serde_json::json!({ "tenant": 7 }));
    assert_eq!(
        ok(store.access(&r.hash).await),
        None,
        "a refresh token is not an access token"
    );
    assert_eq!(ok(store.token_grant(&a.hash).await).as_deref(), Some("g1"));
    assert_eq!(ok(store.token_grant(&r.hash).await).as_deref(), Some("g1"));
    assert_eq!(ok(store.token_grant(&TokenHash::of_str("x")).await), None);
}

/// Rotation replaces the current token once; the old one then reports reuse.
pub async fn rotation_once<S: GrantStore>(store: &S, clock: &FakeClock) {
    let (_, r1) = seeded(store, clock, "g1").await;
    clock.advance(Duration::from_secs(10));
    let (a2, r2) = tokens("g1", "2", clock.now());
    match ok(store
        .rotate_refresh(&r1.hash, &a2, &r2, None, clock.now())
        .await)
    {
        Rotation::Rotated(g) => assert_eq!(g.id, "g1"),
        other => panic!("expected Rotated, got {other:?}"),
    }
    assert!(
        ok(store.access(&a2.hash).await).is_some(),
        "new access token stored"
    );
    let (a3, r3) = tokens("g1", "3", clock.now());
    assert_eq!(
        ok(store
            .rotate_refresh(&r1.hash, &a3, &r3, None, clock.now())
            .await),
        Rotation::Reused {
            grant_id: "g1".to_owned()
        }
    );
    assert_eq!(
        ok(store.access(&a3.hash).await),
        None,
        "a reuse stores nothing"
    );
    let (a4, r4) = tokens("g1", "4", clock.now());
    assert!(matches!(
        ok(store
            .rotate_refresh(&r2.hash, &a4, &r4, None, clock.now())
            .await),
        Rotation::Rotated(_)
    ));
    let (a5, r5) = tokens("g1", "5", clock.now());
    assert_eq!(
        ok(store
            .rotate_refresh(&TokenHash::of_str("mrt_x"), &a5, &r5, None, clock.now())
            .await),
        Rotation::Unknown
    );
}

/// Rotation can narrow the grant's scopes.
pub async fn rotation_narrows<S: GrantStore>(store: &S, clock: &FakeClock) {
    let (_, r1) = seeded(store, clock, "g1").await;
    let (a2, r2) = tokens("g1", "2", clock.now());
    let narrow = scopes("lore:read");
    match ok(store
        .rotate_refresh(&r1.hash, &a2, &r2, Some(&narrow), clock.now())
        .await)
    {
        Rotation::Rotated(g) => assert_eq!(g.scopes, narrow),
        other => panic!("expected Rotated, got {other:?}"),
    }
    assert_eq!(ok(store.grant("g1").await).map(|g| g.scopes), Some(narrow));
}

/// An ended grant's refresh token is unknown.
pub async fn ended_grant_does_not_rotate<S: GrantStore>(store: &S, clock: &FakeClock) {
    let (_, r1) = seeded(store, clock, "g1").await;
    ok(store
        .end_grant("g1", EndReason::RevokedByService, clock.now())
        .await);
    let (a2, r2) = tokens("g1", "2", clock.now());
    assert_eq!(
        ok(store
            .rotate_refresh(&r1.hash, &a2, &r2, None, clock.now())
            .await),
        Rotation::Unknown
    );
}

/// Two refreshes with one token: exactly one rotates.
pub async fn concurrent_rotation<S: GrantStore>(store: &S, clock: &FakeClock) {
    let (_, r1) = seeded(store, clock, "g1").await;
    let now = clock.now();
    let (a2, r2) = tokens("g1", "2", now);
    let (a3, r3) = tokens("g1", "3", now);
    let (x, y) = futures::join!(
        store.rotate_refresh(&r1.hash, &a2, &r2, None, now),
        store.rotate_refresh(&r1.hash, &a3, &r3, None, now)
    );
    let results = [ok(x), ok(y)];
    let rotated = results
        .iter()
        .filter(|r| matches!(r, Rotation::Rotated(_)))
        .count();
    let reused = results
        .iter()
        .filter(|r| matches!(r, Rotation::Reused { .. }))
        .count();
    assert_eq!((rotated, reused), (1, 1), "exactly one winner: {results:?}");
}

/// Two exchanges of one code: exactly one is fresh.
pub async fn concurrent_code_take<S: GrantStore>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    let (g, c) = grant("g1", "alice", "c1", now);
    ok(store.create_grant(&g, &c).await);
    let (x, y) = futures::join!(store.take_code(&c.hash, now), store.take_code(&c.hash, now));
    let results = [ok(x), ok(y)];
    let fresh = results
        .iter()
        .filter(|r| matches!(r, CodeTake::Fresh(_)))
        .count();
    assert_eq!(fresh, 1, "exactly one winner: {results:?}");
}

/// Ending is idempotent and keeps the first reason.
pub async fn end_keeps_first_reason<S: GrantStore>(store: &S, clock: &FakeClock) {
    seeded(store, clock, "g1").await;
    let first = clock.now();
    ok(store.end_grant("g1", EndReason::RefreshReuse, first).await);
    clock.advance(Duration::from_secs(5));
    ok(store
        .end_grant("g1", EndReason::RevokedByService, clock.now())
        .await);
    let g = ok(store.grant("g1").await).expect("grant kept after ending");
    assert_eq!(g.end_reason, Some(EndReason::RefreshReuse));
    assert_eq!(g.ended_at, Some(first));
    ok(store
        .end_grant("missing", EndReason::Idle, clock.now())
        .await);
}

/// Active-grant lookup and the settings-page list.
pub async fn lookups<S: GrantStore>(store: &S, clock: &FakeClock) {
    let now = clock.now();
    ok(store.put_client(&client("c1", now)).await);
    ok(store.put_client(&client("c2", now)).await);
    let (g1, c1) = grant("g1", "alice", "c1", now);
    ok(store.create_grant(&g1, &c1).await);
    clock.advance(Duration::from_secs(1));
    let (g2, mut c2) = grant("g2", "alice", "c2", clock.now());
    c2.hash = TokenHash::of_str("mac_g2");
    ok(store.create_grant(&g2, &c2).await);
    let (g3, mut c3) = grant("g3", "bob", "c1", clock.now());
    c3.hash = TokenHash::of_str("mac_g3");
    ok(store.create_grant(&g3, &c3).await);

    let res = url("https://svc.test/mcp");
    assert_eq!(
        ok(store.active_grant_for("alice", "c1", &res).await).map(|g| g.id),
        Some("g1".into())
    );
    assert_eq!(
        ok(store
            .active_grant_for("alice", "c1", &url("https://other.test/"))
            .await),
        None
    );

    let list = ok(store.grants_for("alice").await);
    let ids: Vec<_> = list.iter().map(|s| s.grant_id.as_str()).collect();
    assert_eq!(ids, ["g2", "g1"], "newest first, alice's only");
    assert_eq!(list[1].client_name, "c1 app");

    ok(store
        .end_grant("g1", EndReason::RevokedByService, clock.now())
        .await);
    assert_eq!(ok(store.active_grant_for("alice", "c1", &res).await), None);
    assert_eq!(ok(store.grants_for("alice").await).len(), 1);
}

/// `touch_grant` records use and never moves backwards.
pub async fn touch_moves_forward<S: GrantStore>(store: &S, clock: &FakeClock) {
    seeded(store, clock, "g1").await;
    let start = clock.now();
    clock.advance(Duration::from_secs(7200));
    ok(store.touch_grant("g1", clock.now()).await);
    ok(store.touch_grant("g1", start).await);
    assert_eq!(
        ok(store.grant("g1").await).map(|g| g.last_used_at),
        Some(clock.now())
    );
}

/// Sweep: expired rows go, lapsed grants end, long-ended grants and unused clients go.
pub async fn sweep<S: GrantStore>(store: &S, clock: &FakeClock) {
    let day = Duration::from_hours(24);
    let start = clock.now();
    ok(store.put_request(&request("r1", start)).await);
    ok(store.put_client(&client("lonely", start)).await);
    let (a, r) = seeded(store, clock, "g1").await;
    let (g2, mut c2) = grant("g2", "bob", "c1", start);
    c2.hash = TokenHash::of_str("mac_g2");
    ok(store.create_grant(&g2, &c2).await);

    clock.advance(Duration::from_hours(2));
    let report = ok(store.sweep(clock.now(), &policy()).await);
    assert_eq!(report.requests, 1, "expired request");
    assert_eq!(report.codes, 2, "expired codes");
    assert_eq!(report.tokens, 1, "expired access token");
    assert_eq!(report.clients, 0, "a 2-hour-old client stays");
    assert_eq!(report.grants_ended, 0);
    assert_eq!(ok(store.access(&a.hash).await), None);
    assert_eq!(
        ok(store.token_grant(&r.hash).await).as_deref(),
        Some("g1"),
        "refresh tokens live with the grant"
    );

    clock.advance(day);
    let report = ok(store.sweep(clock.now(), &policy()).await);
    assert_eq!(
        report.clients, 1,
        "the unused dynamic client goes after 24 h"
    );
    assert!(ok(store.client("lonely").await).is_none());
    assert!(
        ok(store.client("c1").await).is_some(),
        "a client with grants stays"
    );

    clock.set(start + 91 * day);
    ok(store.touch_grant("g2", clock.now()).await);
    let report = ok(store.sweep(clock.now(), &policy()).await);
    assert_eq!(report.grants_ended, 1, "only the idle grant ends");
    assert_eq!(
        ok(store.grant("g1").await).and_then(|g| g.end_reason),
        Some(EndReason::Idle)
    );
    assert!(ok(store.grant("g2").await).is_some_and(|g| g.is_active()));

    clock.set(start + 122 * day);
    let report = ok(store.sweep(clock.now(), &policy()).await);
    assert_eq!(report.grants_deleted, 1, "ended 31 days ago: deleted");
    assert_eq!(ok(store.grant("g1").await), None);
    assert_eq!(
        ok(store.token_grant(&r.hash).await),
        None,
        "its tokens go with it"
    );

    let capped = SweepPolicy {
        max_lifetime: Some(100 * day),
        ..policy()
    };
    let report = ok(store.sweep(clock.now(), &capped).await);
    assert_eq!(report.grants_ended, 1);
    assert_eq!(
        ok(store.grant("g2").await).and_then(|g| g.end_reason),
        Some(EndReason::MaxLifetime)
    );
}

/// Generate the `GrantStore` suite for a store factory (`S` or `Result<S, E>`, maybe async).
///
/// ```ignore
/// mbr_auth_testkit::grant_store_conformance!(mem, async { MemGrantStore::new() });
/// ```
#[macro_export]
macro_rules! grant_store_conformance {
    ($name:ident, $factory:expr) => {
        mod $name {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__grant_store_tests! {
                $factory;
                client_roundtrip, request_taken_once, code_taken_once, issue_and_find,
                rotation_once, rotation_narrows, ended_grant_does_not_rotate,
                concurrent_rotation, concurrent_code_take, end_keeps_first_reason, lookups,
                touch_moves_forward, sweep
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __grant_store_tests {
    ($factory:expr; $($test:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $test() {
                let clock = $crate::FakeClock::new(
                    ::std::time::UNIX_EPOCH + ::std::time::Duration::from_secs(1_700_000_000),
                );
                let store = $crate::__ready!(($factory).await);
                $crate::conformance::grant_store::$test(&store, &clock).await;
            }
        )+
    };
}
