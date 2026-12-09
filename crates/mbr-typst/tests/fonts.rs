//! Bundled fonts: only OFL-licensed `.ttf` files, and a brand needs none (FR-013).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assigning_clones)]

mod common;

use std::path::Path;

use common::{TITLE, brand, content, options, sample};
use mbr_typst::{BUNDLED_FONTS, render_pdf};

#[test]
fn every_bundled_file_is_a_ttf_listed_in_the_ofl_licence() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
    let licence = std::fs::read_to_string(dir.join("OFL.txt")).unwrap();
    assert!(licence.contains("SIL OPEN FONT LICENSE Version 1.1"));
    let mut ttfs = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name == "OFL.txt" {
            continue;
        }
        assert!(
            Path::new(&name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ttf")),
            "{name} is not a .ttf"
        );
        assert!(licence.contains(&name), "{name} is not listed in OFL.txt");
        ttfs.push(name);
    }
    ttfs.sort();
    let mut bundled: Vec<&str> = BUNDLED_FONTS.iter().map(|(n, _)| *n).collect();
    bundled.sort_unstable();
    assert_eq!(ttfs, bundled, "fonts/ and BUNDLED_FONTS disagree");
    for (name, bytes) in BUNDLED_FONTS {
        assert_eq!(
            *bytes,
            std::fs::read(dir.join(name)).unwrap().as_slice(),
            "{name}"
        );
    }
}

#[test]
fn a_brand_without_fonts_renders_with_the_bundled_ones() {
    let mut b = brand();
    b.fonts = vec![];
    let r = render_pdf(&sample(), &b, "sample", &content(), &options()).unwrap();
    assert!(r.pages[0].contains(TITLE));
    assert!(r.fallbacks.is_empty(), "{:?}", r.fallbacks);
}
