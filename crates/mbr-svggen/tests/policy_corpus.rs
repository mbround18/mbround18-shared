//! The vector-only check against hostile and clean documents.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use mbr_svggen::{PolicyMode, RemovedKind, SvgError, VectorPolicy};

fn fixture(dir: &str, name: &str) -> String {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "fixtures", dir, name]
        .iter()
        .collect();
    std::fs::read_to_string(path).expect("fixture")
}

fn names(dir: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(dir);
    let mut out: Vec<String> = std::fs::read_dir(path)
        .expect("fixtures")
        .map(|e| e.expect("entry").file_name().into_string().expect("utf-8"))
        .collect();
    out.sort();
    out
}

/// What each hostile file must lose, as (kind, name).
const EXPECTED: &[(&str, &[(RemovedKind, &str)])] = &[
    ("image-data-url.svg", &[(RemovedKind::Element, "image")]),
    ("image-remote.svg", &[(RemovedKind::Element, "image")]),
    (
        "foreign-object.svg",
        &[(RemovedKind::Element, "foreignObject")],
    ),
    ("script.svg", &[(RemovedKind::Element, "script")]),
    (
        "handlers.svg",
        &[
            (RemovedKind::Attribute, "onload"),
            (RemovedKind::Attribute, "onclick"),
        ],
    ),
    (
        "external-href.svg",
        &[
            (RemovedKind::Reference, "href"),
            (RemovedKind::Element, "a"),
        ],
    ),
    ("css-url-attr.svg", &[(RemovedKind::Reference, "url()")]),
    ("css-url-style.svg", &[(RemovedKind::Reference, "url()")]),
    ("css-import.svg", &[(RemovedKind::Css, "@import")]),
    ("css-font-face.svg", &[(RemovedKind::Css, "@font-face")]),
    (
        "animate-href.svg",
        &[
            (RemovedKind::Element, "a"),
            (RemovedKind::Element, "animate"),
        ],
    ),
    ("set.svg", &[(RemovedKind::Element, "set")]),
];

const FORBIDDEN: &[&str] = &[
    "<image",
    "foreignObject",
    "<script",
    "onload",
    "onclick",
    "https://",
    "data:",
    "@import",
    "@font-face",
    "<animate",
    "<set",
    "javascript:",
];

#[test]
fn repair_removes_and_records_every_hostile_part() {
    let policy = VectorPolicy::default();
    for (file, expected) in EXPECTED {
        let checked = policy
            .check(&fixture("hostile", file))
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        let out = checked.svg.as_str();
        for bad in FORBIDDEN {
            assert!(!out.contains(bad), "{file} still holds {bad}: {out}");
        }
        for (kind, name) in *expected {
            assert!(
                checked
                    .removed
                    .iter()
                    .any(|r| r.kind == *kind && r.name == *name),
                "{file}: expected {kind:?} {name} in {:?}",
                checked.removed
            );
        }
        // Idempotent: the rebuilt document checks clean and comes back the same.
        let again = policy.check(out).expect("re-check");
        assert!(again.removed.is_empty(), "{file}: {:?}", again.removed);
        assert_eq!(again.svg.as_str(), out, "{file}");
    }
}

#[test]
fn repair_keeps_the_safe_parts() {
    let policy = VectorPolicy::default();
    let out = policy
        .check(&fixture("hostile", "css-url-attr.svg"))
        .expect("check")
        .svg;
    assert!(out.as_str().contains("stroke:red"));
    let out = policy
        .check(&fixture("hostile", "css-url-style.svg"))
        .expect("check")
        .svg;
    let kept_rule = ["circle", "{", "fill:blue", "}"].concat();
    assert!(out.as_str().contains(&kept_rule));
    // An unwrapped link keeps the shape inside it.
    let out = policy
        .check(&fixture("hostile", "external-href.svg"))
        .expect("check")
        .svg;
    assert!(out.as_str().contains("<rect"));
}

#[test]
fn strict_refuses_every_hostile_file() {
    let policy = VectorPolicy::builder().mode(PolicyMode::Strict).finish();
    for (file, _) in EXPECTED {
        let err = policy.check(&fixture("hostile", file)).expect_err(file);
        assert_eq!(err.code(), "policy_violation", "{file}");
    }
}

#[test]
fn document_types_are_refused_in_both_modes() {
    for mode in [PolicyMode::Repair, PolicyMode::Strict] {
        let err = VectorPolicy::builder()
            .mode(mode)
            .check(&fixture("hostile", "dtd-entity.svg"))
            .expect_err("dtd");
        assert!(
            matches!(&err, SvgError::PolicyViolation(r) if r[0].kind == RemovedKind::Doctype),
            "{err:?}"
        );
    }
}

#[test]
fn limits_are_errors() {
    let policy = VectorPolicy::default();
    let err = policy
        .check(&fixture("hostile", "deep.svg"))
        .expect_err("deep");
    assert!(
        matches!(err, SvgError::TooComplex { limit: "depth", .. }),
        "{err:?}"
    );
    let many = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">{}</svg>",
        "<rect width=\"1\" height=\"1\"/>".repeat(50_000)
    );
    let err = policy.check(&many).expect_err("many");
    assert!(
        matches!(
            err,
            SvgError::TooComplex {
                limit: "elements",
                ..
            }
        ),
        "{err:?}"
    );
    let shapes = fixture("clean", "shapes.svg");
    let err = VectorPolicy::builder()
        .max_bytes(100)
        .check(&shapes)
        .expect_err("bytes");
    assert!(
        matches!(err, SvgError::TooComplex { limit: "bytes", .. }),
        "{err:?}"
    );
    let paths = fixture("clean", "use-clip-mask.svg");
    let err = VectorPolicy::builder()
        .max_paths(0)
        .check(&paths)
        .expect_err("paths");
    assert!(
        matches!(err, SvgError::TooComplex { limit: "paths", .. }),
        "{err:?}"
    );
}

#[test]
fn non_svg_is_bad_output() {
    let policy = VectorPolicy::default();
    assert_eq!(
        policy.check("not xml").expect_err("text").code(),
        "bad_output"
    );
    assert_eq!(
        policy
            .check("<html xmlns=\"http://www.w3.org/1999/xhtml\"/>")
            .expect_err("html")
            .code(),
        "bad_output"
    );
    assert_eq!(
        policy.check("<svg/>").expect_err("no namespace").code(),
        "bad_output"
    );
}

/// Every element and attribute, in document order, as `name` and `name=value`.
fn shape(svg: &str) -> Vec<String> {
    let doc = roxmltree::Document::parse(svg).expect("parse");
    let mut out = Vec::new();
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        out.push(node.tag_name().name().to_owned());
        let mut attrs: Vec<String> = node
            .attributes()
            .filter(|a| !(node.parent().is_some_and(|p| p.is_root()) && a.name() == "viewBox"))
            .map(|a| format!("{}={}", a.name(), a.value()))
            .collect();
        attrs.sort();
        out.extend(attrs);
    }
    out
}

#[test]
fn clean_documents_pass_unchanged_in_meaning() {
    let policy = VectorPolicy::builder().mode(PolicyMode::Strict).finish();
    for file in names("clean") {
        let input = fixture("clean", &file);
        let checked = policy
            .check(&input)
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(checked.removed.is_empty(), "{file}: {:?}", checked.removed);
        assert_eq!(shape(&input), shape(checked.svg.as_str()), "{file}");
    }
}

#[test]
fn a_view_box_is_added_from_the_size() {
    let checked = VectorPolicy::default()
        .check(r#"<svg xmlns="http://www.w3.org/2000/svg" width="40px" height="20"><rect width="4" height="4"/></svg>"#)
        .expect("check");
    assert!(
        checked.svg.as_str().contains(r#"viewBox="0 0 40 20""#),
        "{}",
        checked.svg
    );
}
