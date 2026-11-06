//! `auth-jwks` health: fetches on first use, degrades on a long-failing refresh.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::fixture;
use jsonwebtoken::Algorithm;
use mbr_auth_jwt::JwksHealth;
use mbr_auth_testkit::Clock as _;
use mbr_health::{HealthCheck, Status};

#[tokio::test]
async fn first_check_fetches_and_reports_up() {
    let f = fixture();
    let check = JwksHealth::new(f.cache.clone());
    assert_eq!(check.name(), "auth-jwks");
    assert_eq!(check.check().await, Status::Up);
    assert_eq!(f.fake.fetch_count(), 1);
    let stats = f.cache.stats();
    assert_eq!(stats.fetches, 1);
    assert_eq!(stats.key_count, 2, "one RSA and one EC key");
    assert_eq!(stats.last_fetch, Some(f.clock.now()));
}

#[tokio::test]
async fn unreachable_issuer_is_down_until_fetched_then_degraded_when_stale() {
    let f = fixture();
    f.fetch.set_failing(true);
    let check = JwksHealth::new(f.cache.clone());
    assert!(matches!(check.check().await, Status::Down(_)));

    f.fetch.set_failing(false);
    f.cache.refresh().await.unwrap();
    assert_eq!(check.check().await, Status::Up);

    f.fetch.set_failing(true);
    f.clock.advance(Duration::from_mins(59));
    assert_eq!(check.check().await, Status::Up, "under four soft ages");
    f.clock.advance(Duration::from_mins(1));
    let status = check.check().await;
    let Status::Degraded(reason) = &status else {
        panic!("expected Degraded, got {status:?}");
    };
    assert!(reason.contains("3600s"), "{reason}");
    // Verification keeps working on the held keys.
    let kid = f.fake.current_kid();
    f.cache.key_for(Some(&kid), Algorithm::RS256).await.unwrap();
}
