//! Contract tests for aggregation (FR-009, research R8/R14) through `HealthChecks::run()`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{PanicCheck, PendingCheck};
use mbr_health::{HealthChecks, HealthFormat, Kind, Overall, StaticCheck, Status};
use serde_json::{Value, json};

fn down(name: &'static str, reason: &'static str) -> StaticCheck {
    StaticCheck::new(name, Status::down(reason))
}

/// 2026-11-05T14:00:00Z.
#[allow(clippy::duration_suboptimal_units)]
fn fixed_now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_793_887_200)
}

#[tokio::test]
async fn hard_down_wins_over_soft_degraded() {
    let checks = HealthChecks::new()
        .hard("db", down("db", "db unreachable"))
        .soft("cache", StaticCheck::new("cache", Status::degraded("slow")))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.overall, Overall::Down);
    assert_eq!(report.status_code(), 503);
    assert_eq!(report.text(), "db: db unreachable");
    assert_eq!(report.first_hard_failure().unwrap().kind, Kind::Hard);
}

#[tokio::test]
async fn degraded_is_200_ok_text() {
    let checks = HealthChecks::new()
        .hard("db", StaticCheck::up("db"))
        .soft("cache", StaticCheck::new("cache", Status::degraded("slow")))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.overall, Overall::Degraded);
    assert_eq!(report.status_code(), 200);
    assert_eq!(report.text(), "ok");
}

#[tokio::test]
async fn all_up() {
    let checks = HealthChecks::new()
        .hard("db", StaticCheck::up("db"))
        .soft("cache", StaticCheck::up("cache"))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.overall, Overall::Up);
    assert_eq!(report.status_code(), 200);
    assert_eq!(report.text(), "ok");
    assert!(report.first_hard_failure().is_none());
}

#[tokio::test]
async fn soft_down_alone_degrades_and_keeps_per_check_status() {
    let checks = HealthChecks::new()
        .soft("cache", down("cache", "cold"))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.overall, Overall::Degraded);
    assert_eq!(report.status_code(), 200);
    let json = report.json();
    assert_eq!(json["status"], "degraded");
    assert_eq!(json["checks"]["cache"]["status"], "down");
    assert_eq!(json["checks"]["cache"]["reason"], "cold");
}

#[tokio::test(start_paused = true)]
async fn hard_timeout_is_down_and_bounded() {
    let checks = HealthChecks::new()
        .hard("db", PendingCheck)
        .hard("other", StaticCheck::up("other"))
        .timeout(Duration::from_secs(5))
        .finish();
    let start = tokio::time::Instant::now();
    let report = checks.run().await;
    let elapsed = start.elapsed();
    assert!(
        elapsed <= Duration::from_secs(5) + Duration::from_millis(50),
        "run took {elapsed:?}; checks must run concurrently and be bounded by the timeout"
    );
    assert_eq!(report.overall, Overall::Down);
    assert_eq!(report.status_code(), 503);
    assert_eq!(report.text(), "db: timeout after 5s");
    assert_eq!(report.checks[0].status, Status::down("timeout after 5s"));
    assert_eq!(report.checks[0].duration, Duration::from_secs(5));
    assert_eq!(report.checks[1].status, Status::Up);
}

#[tokio::test]
async fn panic_is_isolated() {
    let checks = HealthChecks::new()
        .hard("boom", PanicCheck)
        .hard("db", StaticCheck::up("db"))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.checks[0].status, Status::down("panicked"));
    assert_eq!(report.checks[1].status, Status::Up);
    assert_eq!(report.text(), "boom: panicked");
}

#[tokio::test]
async fn text_names_first_registered_failing_hard_check() {
    let checks = HealthChecks::new()
        .soft("cache", down("cache", "cold"))
        .hard("nats", down("nats", "no route"))
        .hard("db", down("db", "db unreachable"))
        .finish();
    let report = checks.run().await;
    assert_eq!(report.text(), "nats: no route");
}

#[test]
#[should_panic(expected = "duplicate")]
fn duplicate_name_panics() {
    let _ = HealthChecks::new()
        .hard("db", StaticCheck::up("db"))
        .hard("db", StaticCheck::up("db"));
}

#[tokio::test]
async fn json_shape_matches_contract() {
    let checks = HealthChecks::new()
        .hard("db", StaticCheck::up("db"))
        .soft(
            "redis",
            StaticCheck::new("redis", Status::degraded("redis slow")),
        )
        .format(HealthFormat::Json)
        .now_fn(fixed_now)
        .finish();
    assert_eq!(checks.format(), HealthFormat::Json);
    assert!(!checks.is_empty());
    let json = checks.run().await.json();
    assert_eq!(
        json,
        json!({
            "status": "degraded",
            "checks": {
                "db": {"status": "up", "durationMs": 0},
                "redis": {"status": "degraded", "reason": "redis slow", "durationMs": 0},
            },
            "timestamp": "2026-11-05T14:00:00.000Z",
        })
    );
    assert!(matches!(
        json["checks"]["db"]["durationMs"],
        Value::Number(_)
    ));
    // Registration order is preserved in the object.
    let keys: Vec<&String> = json["checks"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["db", "redis"]);
}

#[tokio::test]
async fn empty_registry_is_up() {
    let checks = HealthChecks::new().finish();
    assert!(checks.is_empty());
    assert_eq!(checks.format(), HealthFormat::Text);
    let report = checks.run().await;
    assert_eq!(report.overall, Overall::Up);
    assert_eq!(report.json()["checks"], json!({}));
}
