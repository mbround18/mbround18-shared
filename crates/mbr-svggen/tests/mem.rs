//! The in-memory generator passes the suite, and code written against the port runs on it.
#![cfg(all(feature = "mem", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_svggen::{
    CancellationToken, DynSvgGenerator, MemSvgGenerator, SvgError, SvgGenerator, SvgRevision,
    testkit,
};

#[tokio::test]
async fn mem_passes_the_suite() {
    testkit::run_suite(&MemSvgGenerator::new()).await;
}

#[tokio::test]
async fn mem_can_be_unreachable() {
    let generator = MemSvgGenerator::new();
    generator.set_unreachable(true);
    assert_eq!(generator.health().await, Err(SvgError::Unreachable));
    let result = generator
        .generate(testkit::request(), CancellationToken::new())
        .await;
    assert!(matches!(result, Err(SvgError::Unreachable)));
}

#[tokio::test]
async fn the_dyn_handle_revises_too() {
    let generator = DynSvgGenerator::new(MemSvgGenerator::new());
    let image = generator
        .generate(testkit::request(), CancellationToken::new())
        .await
        .expect("generate");
    let revised = generator
        .revise(
            SvgRevision::new(image.svg, "warmer sky", 128, 96),
            CancellationToken::new(),
        )
        .await
        .expect("revise");
    testkit::assert_vector_only(&revised, "the_dyn_handle_revises_too");
    assert_eq!(generator.describe().adapter, "mem");
}
