//! Contract tests for `Readiness` (contracts/health-check-trait.md §Readiness as a check).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use mbr_health::{HealthCheck, Readiness, ReadinessCheck, Status};

#[tokio::test]
async fn flags_gate_in_declaration_order() {
    let r = Readiness::flags(&["synced", "config_applied"]);
    assert!(!r.is_ready());
    assert!(!r.get("synced"));
    assert_eq!(r.check().await, Status::down("not synced"));
    assert_eq!(r.name(), "readiness");

    r.set("synced", true);
    assert!(r.get("synced"));
    assert_eq!(r.check().await, Status::down("not config_applied"));
    assert_eq!(r.unmet().as_deref(), Some("not config_applied"));

    r.set("config_applied", true);
    assert!(r.is_ready());
    assert_eq!(r.unmet(), None);
    assert_eq!(r.check().await, Status::Up);

    r.set("synced", false);
    assert_eq!(r.check().await, Status::down("not synced"));
}

#[test]
#[should_panic(expected = "unknown readiness flag")]
fn unknown_flag_panics() {
    Readiness::flags(&["a"]).set("nope", true);
}

#[tokio::test]
async fn max_cycle_age_requires_fresh_cycle() {
    let r = Readiness::flags(&["synced"]).max_cycle_age(Duration::from_secs(30));
    r.set("synced", true);
    assert_eq!(r.check().await, Status::down("no cycle completed yet"));

    r.last_cycle(Instant::now().checked_sub(Duration::from_secs(31)).unwrap());
    assert_eq!(r.check().await, Status::down("last cycle older than 30s"));

    r.last_cycle(Instant::now().checked_sub(Duration::from_secs(1)).unwrap());
    assert_eq!(r.check().await, Status::Up);
}

#[tokio::test]
async fn flags_take_precedence_over_cycle_age() {
    let r = Readiness::flags(&["synced"]).max_cycle_age(Duration::from_secs(30));
    assert_eq!(r.check().await, Status::down("not synced"));
}

#[tokio::test]
async fn clone_shares_state_and_custom_name() {
    let r = Readiness::flags(&["synced"]);
    let named = ReadinessCheck::new("sync", r.clone());
    assert_eq!(named.name(), "sync");
    assert_eq!(named.check().await, Status::down("not synced"));
    r.set("synced", true);
    assert_eq!(named.check().await, Status::Up);
    assert!(r.clone().is_ready());
}
