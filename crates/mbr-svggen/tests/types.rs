//! Request validation, quoting the data model's rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_svggen::{SvgError, SvgRequest};

fn field(req: &SvgRequest) -> Option<&'static str> {
    match req.validate() {
        Ok(()) => None,
        Err(SvgError::Invalid(f)) => Some(f),
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn prompt_is_1_to_4000_characters_after_trimming() {
    assert_eq!(field(&SvgRequest::new("   ", 64, 64)), Some("prompt"));
    assert_eq!(field(&SvgRequest::new("é".repeat(4_000), 64, 64)), None);
    assert_eq!(
        field(&SvgRequest::new("a".repeat(4_001), 64, 64)),
        Some("prompt")
    );
}

#[test]
fn sides_are_16_to_4096() {
    assert_eq!(field(&SvgRequest::new("x", 15, 64)), Some("width"));
    assert_eq!(field(&SvgRequest::new("x", 16, 4_096)), None);
    assert_eq!(field(&SvgRequest::new("x", 64, 4_097)), Some("height"));
}

#[test]
fn style_holds_up_to_8_hints() {
    let mut req = SvgRequest::new("x", 64, 64);
    for i in 0..8 {
        req = req.with_style(format!("s{i}"));
    }
    assert_eq!(field(&req), None);
    assert_eq!(field(&req.with_style("ninth")), Some("style"));
    assert_eq!(
        field(&SvgRequest::new("x", 64, 64).with_style(" ")),
        Some("style")
    );
}

#[test]
fn rounds_are_1_to_8_default_3() {
    let req = SvgRequest::new("x", 64, 64);
    assert_eq!(req.rounds(), 3);
    assert_eq!(field(&req.clone().with_rounds(0)), Some("rounds"));
    assert_eq!(field(&req.clone().with_rounds(8)), None);
    assert_eq!(field(&req.with_rounds(9)), Some("rounds"));
}

#[test]
fn palette_is_2_to_64_default_16() {
    let req = SvgRequest::new("x", 64, 64);
    assert_eq!(req.palette(), 16);
    assert_eq!(field(&req.clone().with_palette(1)), Some("palette"));
    assert_eq!(field(&req.clone().with_palette(64)), None);
    assert_eq!(field(&req.with_palette(65)), Some("palette"));
}

#[test]
fn debug_hides_the_prompt() {
    let req = SvgRequest::new("a secret lighthouse", 64, 64);
    let text = format!("{req:?}");
    assert!(!text.contains("secret"), "{text}");
    assert!(text.contains("prompt_chars: 19"), "{text}");
}
