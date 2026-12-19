//! 023 T015: the conformance suite against `MemVideoGenerator`, and each error code.
#![cfg(all(feature = "mem", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

/// Makes the error a failing generator returns.
type MakeError = fn() -> VideoError;

use mbr_health::{HealthCheck, Status};
use mbr_videogen::{
    CancellationToken, DynVideoGenerator, MemVideoGenerator, VideoError, VideoGenerator, testkit,
};

#[tokio::test]
async fn mem_passes_the_happy_path() {
    testkit::conformance(MemVideoGenerator::new).await;
    testkit::run_happy_path(&DynVideoGenerator::new(MemVideoGenerator::new())).await;
}

#[tokio::test]
async fn mem_cancels_promptly() {
    testkit::cancels_promptly(&MemVideoGenerator::new().delay(Duration::MAX)).await;
}

#[tokio::test]
async fn mem_fails_with_each_code() {
    let cases: [(MakeError, &str); 7] = [
        (|| VideoError::Unreachable, "generator_unreachable"),
        (|| VideoError::Busy, "other"),
        (|| VideoError::OutOfMemory, "out_of_memory"),
        (|| VideoError::Timeout, "timeout"),
        (|| VideoError::BadOutput("x".into()), "bad_output"),
        (|| VideoError::Protocol("x".into()), "other"),
        (
            || VideoError::InvalidFrames {
                requested: 100,
                below: 97,
                above: 105,
            },
            "other",
        ),
    ];
    for (error, code) in cases {
        testkit::fails_with(&MemVideoGenerator::new().fail_with(error), code).await;
    }
}

#[tokio::test]
async fn health_reports_through_the_dyn_handle() {
    testkit::health_is_down(&MemVideoGenerator::new().unhealthy()).await;
    let up = DynVideoGenerator::new(MemVideoGenerator::new());
    assert_eq!(up.name(), "videogen");
    assert_eq!(up.check().await, Status::Up);
    let down = DynVideoGenerator::new(MemVideoGenerator::new().unhealthy());
    assert_eq!(down.check().await, Status::down("generator_unreachable"));
}

#[tokio::test]
async fn calls_are_counted_across_clones_and_raw_frames_are_optional() {
    let generator = MemVideoGenerator::new();
    let clone = generator.clone();
    let plain = clone
        .generate(testkit::request(Some(1)), CancellationToken::new())
        .await
        .unwrap();
    assert!(plain.raw_frames.is_none());
    let raw = generator
        .generate(
            testkit::request(Some(1)).with_raw_frames(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let frames = raw.raw_frames.expect("asked for raw frames");
    assert_eq!(frames.len(), 9);
    assert!(frames.iter().all(|f| f.len() == 512 * 512 * 3));
    assert_eq!(generator.calls(), 2);
    assert!(
        MemVideoGenerator::MP4.starts_with(&[0, 0, 0]) && &MemVideoGenerator::MP4[4..8] == b"ftyp"
    );
}
