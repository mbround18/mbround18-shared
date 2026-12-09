//! The sandbox: no packages, no host files, no system fonts, no clock, and no
//! CSL/XML input (the guard behind the quick-xml advisory exception).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assigning_clones)]

mod common;

use std::collections::BTreeMap;

use common::{brand, content, options, sample, single, timestamp};
use mbr_typst::{Logo, LogoFormat, Options, RenderError, TemplateSet, render_pdf};
use serde_json::json;

fn refused(source: &str) -> RenderError {
    render_pdf(&single(source), &brand(), "doc", &json!({}), &options())
        .map(|r| r.pages)
        .unwrap_err()
}

fn assert_template_error_at_line_1(what: &str, err: &RenderError) {
    match err {
        RenderError::Template { file, line, .. } => {
            assert_eq!((file.as_str(), *line), ("/main.typ", 1), "{what}: {err:?}");
        }
        other => panic!("{what}: expected Template, got {other:?}"),
    }
}

#[test]
fn a_package_import_is_refused() {
    let err = refused("#import \"@preview/x:0.1.0\": *\nHello");
    assert_template_error_at_line_1("package", &err);
    if let RenderError::Template { message, .. } = &err {
        assert!(message.contains("package"), "{message}");
    }
}

#[test]
fn a_host_file_is_refused() {
    for (what, src) in [
        ("absolute", "#read(\"/etc/hostname\")"),
        ("relative escape", "#read(\"../../../Cargo.toml\")"),
        ("manifest", "#read(\"/Cargo.toml\")"),
    ] {
        assert_template_error_at_line_1(what, &refused(src));
    }
}

#[test]
fn an_unknown_virtual_path_is_refused() {
    assert_template_error_at_line_1("unknown", &refused("#json(\"/data.json\")"));
    assert_template_error_at_line_1("logo jpg", &refused("#image(\"/logo.jpg\")"));
}

#[test]
fn the_virtual_files_are_served() {
    let t = single(
        "#let b = json(\"/brand.json\")\n#let c = json(\"/content.json\")\n#b.name #b.palette.accent #b.logo #c.title",
    );
    let r = render_pdf(&t, &brand(), "doc", &content(), &options()).unwrap();
    let text = &r.pages[0];
    for want in [
        "Example Lighthouse Co",
        "#1d4e89",
        "/logo.png",
        "Harbour Lantern",
    ] {
        assert!(text.contains(want), "{want} missing from {text:?}");
    }
}

#[test]
fn an_undecodable_logo_is_an_asset_error() {
    for (format, path) in [
        (LogoFormat::Png, "/logo.png"),
        (LogoFormat::Jpeg, "/logo.jpg"),
        (LogoFormat::Svg, "/logo.svg"),
    ] {
        let mut b = brand();
        b.logo = Some(Logo {
            bytes: b"definitely not an image".to_vec(),
            format,
        });
        match render_pdf(&sample(), &b, "sample", &content(), &options()) {
            Err(RenderError::Asset { path: p }) => assert_eq!(p, path),
            other => panic!("{path}: expected Asset, got {:?}", other.map(|r| r.pages)),
        }
    }
}

#[test]
fn csl_and_xml_files_are_refused_by_the_template_set() {
    for path in ["/style.csl", "/refs.xml", "/nested/Style.CSL", "/a.XML"] {
        let files = BTreeMap::from([
            ("/main.typ".to_owned(), "x".to_owned()),
            (path.to_owned(), "<style/>".to_owned()),
        ]);
        let entries = BTreeMap::from([("doc".to_owned(), "/main.typ".to_owned())]);
        match TemplateSet::new(files, entries, "1") {
            Err(RenderError::Template { file, .. }) => assert_eq!(file, path),
            other => panic!("{path}: expected refusal, got {other:?}"),
        }
    }
}

/// `bibliography` and `cite` both take a CSL style as inline bytes, which
/// would reach quick-xml; neither name exists, by any route.
#[test]
fn bibliography_and_cite_are_not_in_the_library() {
    let csl = "bytes(\"<style xmlns='http://purl.org/net/xmlns/csl'/>\")";
    for (what, src) in [
        (
            "bibliography",
            format!("#bibliography(bytes(\"\"), style: {csl})"),
        ),
        ("cite", format!("#cite(<k>, style: {csl})")),
        (
            "std.bibliography",
            format!("#std.bibliography(bytes(\"\"), style: {csl})"),
        ),
        ("std.cite", format!("#std.cite(<k>, style: {csl})")),
        ("set cite", format!("#set cite(style: {csl})")),
    ] {
        let err = refused(&src);
        assert_template_error_at_line_1(what, &err);
        if let RenderError::Template { message, .. } = &err {
            assert!(
                message.contains("unknown variable") || message.contains("does not contain"),
                "{what}: {message}"
            );
        }
    }
}

#[test]
fn system_fonts_are_never_loaded() {
    // Fonts every Linux, macOS or Windows host has: none is reachable.
    for family in [
        "DejaVu Sans",
        "Liberation Serif",
        "Arial",
        "Helvetica",
        "Noto Sans",
    ] {
        match refused(&format!("#text(font: \"{family}\")[x]")) {
            RenderError::Font { family: f } => assert_eq!(f, family.to_lowercase()),
            other => panic!("{family}: expected Font, got {other:?}"),
        }
    }
    // What is laid out uses only the bundled Inter faces.
    let r = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    assert!(common::contains(&r.pdf, "Inter"), "Inter not embedded");
    assert!(!common::contains(&r.pdf, "DejaVu"));
    assert!(!common::contains(&r.pdf, "Libertinus"));
}

#[test]
fn today_is_the_options_timestamp_in_any_offset() {
    let t = single(
        "#datetime.today().display(\"[year]-[month]-[day]\") / #datetime.today(offset: -10).display(\"[year]-[month]-[day]\") / #datetime.today(offset: 16).display(\"[year]-[month]-[day]\")",
    );
    let r = render_pdf(&t, &brand(), "doc", &json!({}), &options()).unwrap();
    // 2026-09-14T08:30Z: UTC-10 is still the 13th at 22:30, UTC+16 is the 15th.
    assert!(
        r.pages[0].contains("2026-09-14 / 2026-09-13 / 2026-09-15"),
        "{:?}",
        r.pages[0]
    );

    let later = Options::at(
        timestamp()
            .checked_add(jiff::SignedDuration::from_hours(48))
            .unwrap(),
    );
    let r = render_pdf(&t, &brand(), "doc", &json!({}), &later).unwrap();
    assert!(r.pages[0].starts_with("2026-09-16"), "{:?}", r.pages[0]);
}
