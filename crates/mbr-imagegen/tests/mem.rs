//! The in-memory generator (US1) and the conformance suite over it.
#![cfg(all(feature = "mem", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use mbr_imagegen::{
    CancellationToken, DynImageGenerator, GenerateError, GenerateRequest, ImageGenerator,
    MemGenerator, testkit,
};

fn req() -> GenerateRequest {
    GenerateRequest::new("a stag", 1024, 1024, 1 << 20)
        .with_seed(7)
        .with_run_label("job")
}

#[tokio::test]
async fn returns_the_fixed_png_and_reports_the_seed() {
    let generator = MemGenerator::new();
    let first = generator
        .generate(req(), CancellationToken::new())
        .await
        .unwrap();
    let second = generator
        .generate(req(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(&first.bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&first.bytes[12..16], b"IHDR");
    assert!(first.bytes.ends_with(b"IEND\xaeB`\x82"));
    assert_eq!(first, second, "the same bytes every time");
    assert_eq!(first.content_type, "image/png");
    assert_eq!(first.seed_used, Some(7));
    assert_eq!(generator.runs(), 2);
    let unseeded = generator
        .generate(
            GenerateRequest::new("x", 8, 8, 1024),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(unseeded.seed_used, Some(MemGenerator::DEFAULT_SEED));
    let info = generator.describe();
    assert_eq!(info.adapter, "mem");
    assert_eq!(info.workflow_fingerprint, None);
}

#[tokio::test(start_paused = true)]
async fn cancels_promptly() {
    let generator = MemGenerator::new().with_delay(Duration::from_secs(60));
    let cancel = CancellationToken::new();
    let run = tokio::spawn({
        let g = generator.clone();
        let c = cancel.clone();
        async move { g.generate(req(), c).await }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    let cancelled_at = tokio::time::Instant::now();
    cancel.cancel();
    assert_eq!(run.await.unwrap(), Err(GenerateError::Cancelled));
    assert!(cancelled_at.elapsed() <= testkit::CANCEL_WITHIN);
}

#[tokio::test(start_paused = true)]
async fn a_delayed_run_finishes_after_its_delay() {
    let generator = MemGenerator::new().with_delay(Duration::from_secs(3));
    let start = tokio::time::Instant::now();
    generator
        .generate(req(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(3));
}

#[tokio::test]
async fn switches() {
    let oom = MemGenerator::new().out_of_memory();
    assert_eq!(
        oom.generate(req(), CancellationToken::new()).await,
        Err(GenerateError::OutOfMemory)
    );
    oom.health().await.unwrap();
    let down = MemGenerator::new().unreachable();
    assert_eq!(down.health().await, Err(GenerateError::Unreachable));
    assert_eq!(
        down.generate(req(), CancellationToken::new()).await,
        Err(GenerateError::Unreachable)
    );
    let refused = MemGenerator::new().failing(GenerateError::Refused("bad node".into()));
    assert_eq!(
        refused
            .generate(req(), CancellationToken::new())
            .await
            .unwrap_err()
            .code(),
        "workflow_refused"
    );
    let mut tiny = req();
    tiny.max_bytes = 10;
    assert!(matches!(
        MemGenerator::new()
            .generate(tiny, CancellationToken::new())
            .await,
        Err(GenerateError::BadOutput(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn conformance() {
    let generator = MemGenerator::new();
    testkit::run_happy_path(&generator).await;
    testkit::run_happy_path(&DynImageGenerator::new(generator)).await;
    testkit::cancels_promptly(&MemGenerator::new().with_delay(Duration::MAX)).await;
    testkit::cancels_promptly(&MemGenerator::new().with_delay(Duration::from_secs(3600))).await;
    testkit::fails_with(&MemGenerator::new().out_of_memory(), "out_of_memory").await;
    testkit::fails_with(&MemGenerator::new().unreachable(), "generator_unreachable").await;
    testkit::fails_with(
        &MemGenerator::new().failing(GenerateError::Timeout),
        "timeout",
    )
    .await;
    testkit::fails_with(
        &MemGenerator::new().failing(GenerateError::BadOutput("x".into())),
        "bad_output",
    )
    .await;
    testkit::fails_with(&MemGenerator::new().failing(GenerateError::Busy), "other").await;
    testkit::health_is_down(&MemGenerator::new().unreachable()).await;
}
