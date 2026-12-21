//! Rendering checked documents.
#![cfg(all(feature = "render", feature = "testkit"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_svggen::{VectorPolicy, outline_text, render_png, testkit};

fn doc(name: &str) -> mbr_svggen::SvgDocument {
    let path = format!("{}/tests/fixtures/clean/{name}", env!("CARGO_MANIFEST_DIR"));
    VectorPolicy::default()
        .check(&std::fs::read_to_string(path).expect("fixture"))
        .expect("check")
        .svg
}

#[test]
fn renders_at_small_and_large_sizes() {
    let shapes = doc("shapes.svg");
    for side in [256, 4096] {
        let png = render_png(&shapes, side, side).expect("render");
        assert_eq!(testkit::png_size(&png), Some((side, side)));
    }
}

#[test]
fn rendering_is_repeatable() {
    let gradients = doc("gradients.svg");
    assert_eq!(
        render_png(&gradients, 300, 300).expect("a"),
        render_png(&gradients, 300, 300).expect("b")
    );
}

#[test]
fn outlined_text_has_no_text_elements() {
    let outlined = outline_text(&doc("text.svg"), &VectorPolicy::default()).expect("outline");
    assert!(!outlined.as_str().contains("<text"), "{outlined}");
}

#[test]
fn zero_sizes_are_invalid() {
    assert_eq!(
        render_png(&doc("shapes.svg"), 0, 10)
            .expect_err("zero")
            .code(),
        "invalid_request"
    );
}
