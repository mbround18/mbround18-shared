//! The handle is an `mbr-health` check, so readiness picks it up with no glue (US1-6).
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_health::{HealthChecks, Overall};
use mbr_imagegen::{DynImageGenerator, MemGenerator};

#[tokio::test]
async fn readiness_follows_the_generator() {
    let up = HealthChecks::new()
        .hard("imagegen", DynImageGenerator::new(MemGenerator::new()))
        .finish();
    assert_eq!(up.run().await.overall, Overall::Up);

    let down = HealthChecks::new()
        .hard(
            "imagegen",
            DynImageGenerator::new(MemGenerator::new().unreachable()),
        )
        .finish();
    let report = down.run().await;
    assert_eq!(report.overall, Overall::Down);
    let failure = report.first_hard_failure().unwrap();
    assert!(
        report.json().to_string().contains("generator_unreachable"),
        "{failure:?}"
    );
}
