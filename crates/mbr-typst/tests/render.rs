//! Rendering: PDF bytes, page text, PNG pages, limits and error locations.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assigning_clones)]

mod common;

use std::collections::BTreeMap;
use std::time::Instant;

use common::{TITLE, all_text, brand, contains, content, options, sample, single};
use mbr_typst::{Brand, PngOptions, RenderError, TemplateSet, render_pdf};
use serde_json::json;

#[test]
fn the_fixture_renders_a_dated_reproducible_pdf_with_its_title_in_the_text() {
    let first = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    let second = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();

    assert!(first.pdf.starts_with(b"%PDF-"), "not a PDF");
    assert_eq!(first.pdf, second.pdf, "renders differ");
    assert_eq!(first.sha256, second.sha256);
    assert_eq!(first.pages.len(), 2);
    assert!(first.pages[0].contains(TITLE), "{:?}", first.pages[0]);
    assert!(
        first.pages[1].contains("Lamp oil restocked"),
        "{:?}",
        first.pages[1]
    );
    // today() is the options' timestamp, not the clock.
    assert!(
        first.pages[0].contains("2026-09-14"),
        "{:?}",
        first.pages[0]
    );
    // The brand reached the template through /brand.json.
    assert!(first.pages[0].contains("Example Lighthouse Co"));
    assert!(first.images.is_empty(), "no PNG unless asked for");
    assert!(first.fallbacks.is_empty(), "{:?}", first.fallbacks);
}

#[test]
fn page_size_comes_from_the_template() {
    let t = single(
        "#set page(width: 960pt, height: 540pt)\nOne\n#pagebreak()\nTwo\n#pagebreak()\nThree",
    );
    let r = render_pdf(&t, &brand(), "doc", &json!({}), &options()).unwrap();
    assert_eq!(r.pages.len(), 3);
    let boxes = r
        .pdf
        .windows(22)
        .filter(|w| *w == b"/MediaBox[0 0 960 540]")
        .count();
    assert_eq!(boxes, 3, "every page is 960x540");
}

#[test]
fn the_ident_and_timestamp_are_the_only_identity_in_the_bytes() {
    let a = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    let mut other = options();
    other.ident = "doc-0002".to_owned();
    let b = render_pdf(&sample(), &brand(), "sample", &content(), &other).unwrap();
    assert_ne!(a.pdf, b.pdf);
    assert_eq!(a.pages, b.pages);
    // The PDF's date is the options' timestamp, whatever the clock says.
    assert!(contains(&a.pdf, "D:20260914083000"), "no timestamp in PDF");
    let today = jiff::Timestamp::now().strftime("D:%Y%m%d").to_string();
    if today != "D:20260914" {
        assert!(!contains(&a.pdf, &today), "the clock leaked into the PDF");
    }
}

#[test]
fn max_pages_refuses_a_longer_document() {
    let mut o = options();
    o.max_pages = Some(1);
    match render_pdf(&sample(), &brand(), "sample", &content(), &o) {
        Err(RenderError::TooManyPages { limit, got }) => assert_eq!((limit, got), (1, 2)),
        other => panic!(
            "expected TooManyPages, got {:?}",
            other.map(|r| r.pages.len())
        ),
    }
    o.max_pages = Some(2);
    assert_eq!(
        render_pdf(&sample(), &brand(), "sample", &content(), &o)
            .unwrap()
            .pages
            .len(),
        2
    );
}

#[test]
fn a_fifty_page_document_renders_within_budget() {
    let items: Vec<_> = (0..1500)
        .map(|i| json!({ "title": format!("Entry number {i}") }))
        .collect();
    let content = json!({ "title": TITLE, "summary": "Long.", "items": items });
    let t = Instant::now();
    let r = render_pdf(&sample(), &brand(), "sample", &content, &options()).unwrap();
    let elapsed = t.elapsed();
    println!("{} pages in {elapsed:?}", r.pages.len());
    assert!(r.pages.len() > 30, "{} pages", r.pages.len());
    // Unoptimised typst is ~30x slower, so a debug run only guards against a runaway.
    let budget = if cfg!(debug_assertions) { 60 } else { 10 };
    assert!(elapsed.as_secs() < budget, "took {elapsed:?}");
}

#[test]
fn the_brand_logo_is_served_at_its_virtual_path() {
    let r = render_pdf(&sample(), &brand(), "sample", &content(), &options()).unwrap();
    assert!(contains(&r.pdf, "/Subtype/Image"), "logo not embedded");

    // Without a logo, /logo.png does not exist.
    let t = single("#image(\"/logo.png\")");
    let mut no_logo = brand();
    no_logo.logo = None;
    match render_pdf(&t, &no_logo, "doc", &json!({}), &options()) {
        Err(RenderError::Template { file, line, .. }) => {
            assert_eq!((file.as_str(), line), ("/main.typ", 1));
        }
        other => panic!("expected Template, got {:?}", other.map(|r| r.pages)),
    }
    // brand.logo is null in /brand.json, so the sample skips it.
    let r = render_pdf(&sample(), &no_logo, "sample", &content(), &options()).unwrap();
    assert!(!contains(&r.pdf, "/Subtype/Image"));
}

#[test]
fn a_font_the_brand_does_not_carry_is_a_font_error() {
    let t = single("#text(font: \"Comic Sans MS\")[Hi]");
    match render_pdf(&t, &brand(), "doc", &json!({}), &options()) {
        Err(RenderError::Font { family }) => assert_eq!(family, "comic sans ms"),
        other => panic!("expected Font, got {:?}", other.map(|r| r.pages)),
    }
}

#[test]
fn a_template_cannot_claim_the_virtual_data_paths() {
    for reserved in ["/brand.json", "/content.json", "/logo.png", "/logo.svg"] {
        let files = BTreeMap::from([
            ("/main.typ".to_owned(), "x".to_owned()),
            (reserved.to_owned(), "{}".to_owned()),
        ]);
        let entries = BTreeMap::from([("doc".to_owned(), "/main.typ".to_owned())]);
        assert!(
            TemplateSet::new(files, entries, "1").is_err(),
            "{reserved} accepted"
        );
    }
}

#[test]
fn template_set_entries_must_name_its_files_and_documents_must_exist() {
    let files = BTreeMap::from([("/main.typ".to_owned(), "x".to_owned())]);
    let entry = |p: &str| BTreeMap::from([("doc".to_owned(), p.to_owned())]);
    assert!(TemplateSet::new(files.clone(), entry("/other.typ"), "1").is_err());
    assert!(TemplateSet::new(files.clone(), entry("/main.typ"), "").is_err());
    assert!(
        TemplateSet::new(
            BTreeMap::from([("main.typ".to_owned(), "x".to_owned())]),
            entry("main.typ"),
            "1"
        )
        .is_err(),
        "relative paths are refused"
    );
    let set = TemplateSet::new(files, entry("/main.typ"), "7").unwrap();
    assert_eq!(set.version(), "7");
    assert_eq!(set.documents().collect::<Vec<_>>(), ["doc"]);

    match render_pdf(&sample(), &brand(), "missing", &content(), &options()) {
        Err(RenderError::UnknownDocument(d)) => assert_eq!(d, "missing"),
        other => panic!("expected UnknownDocument, got {:?}", other.map(|r| r.pages)),
    }
}

fn png_size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[test]
fn png_output_is_one_image_per_page_sized_by_density_and_reproducible() {
    let t = single("#set page(width: 960pt, height: 540pt)\nOne\n#pagebreak()\nTwo");
    let at = |pixel_per_pt| {
        let mut o = options();
        o.png = Some(PngOptions { pixel_per_pt });
        render_pdf(&t, &brand(), "doc", &json!({}), &o)
            .unwrap()
            .images
    };
    let all = at(1.0);
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|p| png_size(p) == (960, 540)));
    assert_eq!(all, at(1.0), "renders differ");
    let half = at(0.5);
    assert_eq!(png_size(&half[0]), (480, 270));
}

#[test]
fn png_output_enforces_the_same_rules_and_a_density_range() {
    let mut o = options();
    o.png = Some(PngOptions::default());
    o.max_pages = Some(1);
    assert!(matches!(
        render_pdf(&sample(), &brand(), "sample", &content(), &o),
        Err(RenderError::TooManyPages { .. })
    ));
    o.max_pages = None;
    for bad in [0.0, 0.2, 8.5, f32::NAN] {
        o.png = Some(PngOptions { pixel_per_pt: bad });
        assert!(
            matches!(
                render_pdf(&sample(), &brand(), "sample", &content(), &o),
                Err(RenderError::Input { .. })
            ),
            "{bad} accepted"
        );
    }
    o.png = Some(PngOptions::default());
    let r = render_pdf(&sample(), &brand(), "sample", &content(), &o).unwrap();
    assert_eq!(r.images.len(), r.pages.len());
}

#[test]
fn a_syntax_error_reports_its_file_and_line() {
    let files = BTreeMap::from([
        (
            "/main.typ".to_owned(),
            "#import \"/parts/body.typ\": body\n#body".to_owned(),
        ),
        (
            "/parts/body.typ".to_owned(),
            "// a helper\n#let body = [fine]\n#let broken = (\n".to_owned(),
        ),
    ]);
    let set = TemplateSet::new(
        files,
        BTreeMap::from([("doc".to_owned(), "/main.typ".to_owned())]),
        "1",
    )
    .unwrap();
    match render_pdf(&set, &brand(), "doc", &json!({}), &options()) {
        Err(RenderError::Template {
            file,
            line,
            message,
        }) => {
            assert_eq!(file, "/parts/body.typ", "{message}");
            assert_eq!(line, 3, "{message}");
        }
        other => panic!("expected Template, got {:?}", other.map(|r| r.pages)),
    }
}

#[test]
fn a_content_shape_the_template_cannot_use_reports_its_json_pointer() {
    let mut c = content();
    c["items"][1]["title"] = json!(42);
    match render_pdf(&sample(), &brand(), "sample", &c, &options()) {
        Err(RenderError::Data { path, message }) => {
            assert_eq!(path, "/items/1/title");
            assert_eq!(message, "expected a string");
        }
        other => panic!("expected Data, got {:?}", other.map(|r| r.pages)),
    }
    let mut c = content();
    c.as_object_mut().unwrap().remove("summary");
    match render_pdf(&sample(), &brand(), "sample", &c, &options()) {
        Err(e @ RenderError::Data { .. }) => {
            assert!(matches!(&e, RenderError::Data { path, .. } if path == "/summary"));
            // Display names the path, never a content value.
            assert!(!e.to_string().contains(TITLE), "{e}");
        }
        other => panic!("expected Data, got {:?}", other.map(|r| r.pages)),
    }
}

#[test]
fn error_display_never_contains_content_values() {
    let secret = "zz-private-value-91";
    let t = single("#let c = json(\"/content.json\")\n#panic(c.secret)");
    let err = render_pdf(
        &t,
        &brand(),
        "doc",
        &json!({ "secret": secret }),
        &options(),
    )
    .unwrap_err();
    assert!(!err.to_string().contains(secret), "{err}");

    let t = single("#let c = json(\"/content.json\")\n#int(c.secret)");
    let err = render_pdf(
        &t,
        &brand(),
        "doc",
        &json!({ "secret": secret }),
        &options(),
    )
    .unwrap_err();
    assert!(!err.to_string().contains(secret), "{err}");
}

#[test]
fn brand_fonts_are_served_after_the_bundled_ones_and_bad_faces_are_refused() {
    let mut b: Brand = brand();
    b.fonts = vec![mbr_typst::FontFamily {
        name: "Broken Sans".to_owned(),
        faces: vec![b"not a font".to_vec()],
    }];
    match render_pdf(&sample(), &b, "sample", &content(), &options()) {
        Err(RenderError::Font { family }) => assert_eq!(family, "Broken Sans"),
        other => panic!("expected Font, got {:?}", other.map(|r| r.pages)),
    }
    // A real face (the bundled Bold, renamed) is accepted and named in /brand.json.
    b.fonts = vec![mbr_typst::FontFamily {
        name: "House Bold".to_owned(),
        faces: vec![mbr_typst::BUNDLED_FONTS[1].1.to_vec()],
    }];
    let t = single("#let b = json(\"/brand.json\")\n#b.fonts.join(\",\")");
    let r = render_pdf(&t, &b, "doc", &json!({}), &options()).unwrap();
    assert!(all_text(&r.pages).contains("House Bold"), "{:?}", r.pages);
}
