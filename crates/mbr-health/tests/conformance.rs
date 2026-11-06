//! `testkit::assert_check_contract` against the reference checks (US5 / SC-003).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{NamelessCheck, PendingCheck};
use mbr_health::testkit::assert_check_contract;
use mbr_health::{HealthChecks, Overall, Readiness, ReadinessCheck, StaticCheck, Status};

#[tokio::test]
async fn static_check_conforms() {
    assert_check_contract(&StaticCheck::up("db")).await;
    assert_check_contract(&StaticCheck::new("db", Status::degraded("slow"))).await;
}

#[tokio::test]
async fn readiness_conforms_even_when_down() {
    let r = Readiness::flags(&["a"]);
    assert_check_contract(&r).await;
    assert_check_contract(&ReadinessCheck::new("sync", r)).await;
}

#[tokio::test]
#[should_panic(expected = "name")]
async fn empty_name_fails() {
    assert_check_contract(&NamelessCheck).await;
}

#[tokio::test(start_paused = true)]
#[should_panic(expected = "did not resolve")]
async fn pending_fails() {
    assert_check_contract(&PendingCheck).await;
}

#[tokio::test]
async fn soft_down_is_degraded_200() {
    let report = HealthChecks::new()
        .soft("cache", StaticCheck::new("cache", Status::down("cold")))
        .finish()
        .run()
        .await;
    assert_eq!(report.overall, Overall::Degraded);
    assert_eq!(report.status_code(), 200);
}
