//! Store-level conformance cases shared by `tests/mem.rs` and `tests/pg.rs`: the T017
//! behaviours at the `IdempotencyStore` port, so every adapter is held to the same rules.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::{HeaderValue, Method, Uri};
use mbr_idempotency::{
    Claim, Fingerprint, IdempotencyKey, IdempotencyStore, RecordKey, StoredResponse,
};

pub const LEASE: Duration = Duration::from_secs(60);
pub const TTL: Duration = Duration::from_secs(3600);

/// A fixed, whole-second start time (Postgres keeps microseconds; whole seconds survive).
pub fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

pub fn rk(principal: &str, key: &str) -> RecordKey {
    RecordKey::new(principal, IdempotencyKey::parse(key).unwrap())
}

pub fn fp(body: &str) -> Fingerprint {
    Fingerprint::compute(
        &Method::POST,
        &Uri::from_static("/api/notes"),
        body.as_bytes(),
    )
}

pub fn response() -> StoredResponse {
    StoredResponse {
        status: 201,
        headers: vec![
            (
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (
                http::header::LOCATION,
                HeaderValue::from_static("/api/notes/n-1"),
            ),
        ],
        body: Bytes::from_static(br#"{"id":"n-1"}"#),
    }
}

pub async fn fresh_then_in_flight<S: IdempotencyStore>(s: &S) {
    let k = rk("p", "fresh-in-flight");
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::InFlight
    );
}

pub async fn complete_then_replay<S: IdempotencyStore>(s: &S) {
    let k = rk("p", "replay");
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    s.complete(&k, response(), t0() + TTL).await.unwrap();
    let later = t0() + Duration::from_secs(10);
    assert_eq!(
        s.claim(&k, fp("a"), later, LEASE, TTL).await.unwrap(),
        Claim::Replay(response())
    );
}

pub async fn different_fingerprint_is_mismatch<S: IdempotencyStore>(s: &S) {
    let k = rk("p", "mismatch");
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    assert_eq!(
        s.claim(&k, fp("b"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Mismatch
    );
    s.complete(&k, response(), t0() + TTL).await.unwrap();
    assert_eq!(
        s.claim(&k, fp("b"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Mismatch
    );
}

pub async fn expired_lease_is_reclaimed<S: IdempotencyStore>(s: &S) {
    let k = rk("p", "lease");
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    let almost = t0() + LEASE - Duration::from_secs(1);
    assert_eq!(
        s.claim(&k, fp("a"), almost, LEASE, TTL).await.unwrap(),
        Claim::InFlight
    );
    let over = t0() + LEASE;
    assert_eq!(
        s.claim(&k, fp("a"), over, LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
}

pub async fn release_frees_in_flight_only<S: IdempotencyStore>(s: &S) {
    let k = rk("p", "release");
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    s.release(&k).await.unwrap();
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    s.complete(&k, response(), t0() + TTL).await.unwrap();
    s.release(&k).await.unwrap();
    assert_eq!(
        s.claim(&k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Replay(response()),
        "release must not drop a completed record"
    );
}

pub async fn expired_record_is_fresh_and_swept<S: IdempotencyStore>(s: &S) {
    let (k1, k2) = (rk("sweep", "one"), rk("sweep", "two"));
    for k in [&k1, &k2] {
        assert_eq!(
            s.claim(k, fp("a"), t0(), LEASE, TTL).await.unwrap(),
            Claim::Fresh
        );
        s.complete(k, response(), t0() + TTL).await.unwrap();
    }
    let expired = t0() + TTL;
    assert_eq!(
        s.claim(&k1, fp("a"), expired, LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    // k2 expired; k1 was re-claimed and lives until expired + TTL.
    assert!(s.sweep(expired).await.unwrap() >= 1);
    assert_eq!(
        s.claim(&k2, fp("a"), expired, LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    assert_eq!(
        s.claim(&k1, fp("a"), expired, LEASE, TTL).await.unwrap(),
        Claim::InFlight
    );
}

pub async fn principals_are_isolated<S: IdempotencyStore>(s: &S) {
    let (a, b) = (rk("alice", "shared"), rk("bob", "shared"));
    assert_eq!(
        s.claim(&a, fp("a"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    assert_eq!(
        s.claim(&b, fp("b"), t0(), LEASE, TTL).await.unwrap(),
        Claim::Fresh
    );
    s.complete(&a, response(), t0() + TTL).await.unwrap();
    assert_eq!(
        s.claim(&b, fp("b"), t0(), LEASE, TTL).await.unwrap(),
        Claim::InFlight
    );
}

/// Every case, in order. Each uses its own keys, so they can share one store.
pub async fn all<S: IdempotencyStore>(s: &S) {
    fresh_then_in_flight(s).await;
    complete_then_replay(s).await;
    different_fingerprint_is_mismatch(s).await;
    expired_lease_is_reclaimed(s).await;
    release_frees_in_flight_only(s).await;
    expired_record_is_fresh_and_swept(s).await;
    principals_are_isolated(s).await;
}
