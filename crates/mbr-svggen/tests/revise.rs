//! Revising a document with a scripted model.
#![cfg(all(feature = "author", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{ScriptedModel, critique, fenced, scene};
use mbr_svggen::{
    AuthorGenerator, CancellationToken, SvgGenerator, SvgRequest, SvgRevision, VectorImage, testkit,
};

/// The layers whose source differs between two documents.
fn changed(before: &str, after: &str) -> Vec<String> {
    let (a, b) = (testkit::groups(before), testkit::groups(after));
    a.keys()
        .chain(b.keys())
        .filter(|id| a.get(*id) != b.get(*id))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

async fn original() -> VectorImage {
    let model = ScriptedModel::new([fenced(&scene("#8ac", "")), critique(7)]);
    AuthorGenerator::builder(Arc::new(model))
        .finish()
        .generate(
            SvgRequest::new("a sky with a bird", 64, 64).with_rounds(1),
            CancellationToken::new(),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_revision_sends_the_document_and_the_instruction_and_checks_the_result() {
    let before = original().await;
    let warmer = scene("#f96", "");
    let model = ScriptedModel::new([fenced(&warmer), critique(8)]);
    let generator = AuthorGenerator::builder(Arc::new(model.clone())).finish();
    let rev = SvgRevision::new(before.svg.clone(), "make the sky warmer", 64, 64);
    let after = generator
        .revise(rev, CancellationToken::new())
        .await
        .unwrap();
    let prompt = model.requests()[0][1].text();
    assert!(prompt.contains("make the sky warmer"));
    assert!(prompt.contains("<g id=\"bird-1\">"), "{prompt}");
    assert_eq!(
        model.requests().len(),
        2,
        "one author call and its critique"
    );
    testkit::assert_vector_only(&after, "revise");
    assert_eq!(
        changed(before.svg.as_str(), after.svg.as_str()),
        vec!["sky".to_owned()]
    );
}

#[tokio::test]
async fn a_revision_that_touches_other_layers_is_caught_by_the_comparison() {
    let before = original().await;
    let both = scene("#f96", "").replace("M10 10", "M20 20");
    let model = ScriptedModel::new([fenced(&both), critique(8)]);
    let generator = AuthorGenerator::builder(Arc::new(model)).finish();
    let rev = SvgRevision::new(before.svg.clone(), "make the sky warmer", 64, 64);
    let after = generator
        .revise(rev, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        changed(before.svg.as_str(), after.svg.as_str()),
        vec!["bird-1".to_owned(), "sky".to_owned()]
    );
}

#[tokio::test]
async fn a_bad_instruction_is_invalid() {
    let before = original().await;
    let generator = AuthorGenerator::builder(Arc::new(ScriptedModel::default())).finish();
    let rev = SvgRevision::new(before.svg, "  ", 64, 64);
    let err = generator
        .revise(rev, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "invalid_request");
}

#[cfg(feature = "trace")]
#[tokio::test]
async fn the_trace_route_cannot_revise() {
    let before = original().await;
    let images = mbr_imagegen::DynImageGenerator::new(mbr_imagegen::MemGenerator::default());
    let trace = mbr_svggen::TraceGenerator::builder(images).finish();
    let rev = SvgRevision::new(before.svg, "warmer", 64, 64);
    let err = trace
        .revise(rev, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.code(), "unsupported");
}
