//! Shared helpers: the invented `fixtures/sample` template set, a brand and a
//! fixed timestamp.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assigning_clones
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mbr_typst::{Brand, Color, Logo, LogoFormat, Options, TemplateSet};

/// 2026-09-14T08:30:00Z.
pub const TS: i64 = 1_789_374_600;

pub const TITLE: &str = "Harbour Lantern Field Notes";

/// A 1x1 opaque PNG.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x38, 0x24, 0x6f, 0x0b,
    0x00, 0x02, 0xc5, 0x01, 0x1f, 0xd7, 0xb5, 0xaf, 0xd8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

pub fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample")
}

pub fn timestamp() -> jiff::Timestamp {
    jiff::Timestamp::from_second(TS).unwrap()
}

pub fn options() -> Options {
    let mut o = Options::at(timestamp());
    o.ident = "doc-0001".to_owned();
    o
}

/// The sample set: every `.typ` file in the fixture, entry `sample`.
pub fn sample() -> TemplateSet {
    let mut files = BTreeMap::new();
    for name in ["main.typ", "lib.typ"] {
        let text = std::fs::read_to_string(fixture_dir().join(name)).unwrap();
        files.insert(format!("/{name}"), text);
    }
    TemplateSet::new(
        files,
        BTreeMap::from([("sample".to_owned(), "/main.typ".to_owned())]),
        "1",
    )
    .unwrap()
}

/// A one-file set whose entry `doc` is `/main.typ` with `source`.
pub fn single(source: &str) -> TemplateSet {
    TemplateSet::new(
        BTreeMap::from([("/main.typ".to_owned(), source.to_owned())]),
        BTreeMap::from([("doc".to_owned(), "/main.typ".to_owned())]),
        "1",
    )
    .unwrap()
}

pub fn content() -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(fixture_dir().join("content.json")).unwrap()).unwrap()
}

pub fn brand() -> Brand {
    Brand {
        name: "Example Lighthouse Co".to_owned(),
        palette: BTreeMap::from([
            ("accent".to_owned(), Color::parse("#1d4e89").unwrap()),
            ("ink".to_owned(), Color::parse("#222222").unwrap()),
        ]),
        logo: Some(Logo {
            bytes: PNG.to_vec(),
            format: LogoFormat::Png,
        }),
        fonts: vec![],
    }
}

pub fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

pub fn all_text(pages: &[String]) -> String {
    pages.join("\n")
}
