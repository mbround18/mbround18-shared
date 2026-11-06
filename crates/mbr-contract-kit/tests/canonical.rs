//! Canonical SDL golden fixtures: the same files the TypeScript `canonicalSdl` test reads.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

use mbr_contract_kit::{canonical_sdl, sdl_hash_str};

/// Four spellings of one schema: they must all hash alike.
const CASES: [&str; 4] = ["basic", "reordered", "described", "extended"];
/// Every golden fixture; `values` covers default-value literals.
const GOLDEN: [&str; 5] = ["basic", "reordered", "described", "extended", "values"];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/contract-hash")
        .join(name)
}

#[test]
fn every_fixture_matches_its_golden_canonical_text_and_hash() {
    for case in GOLDEN {
        let sdl = fs::read_to_string(fixture(&format!("{case}.graphql"))).unwrap();
        let want = fs::read_to_string(fixture(&format!("{case}.canonical.txt"))).unwrap();
        let hash = fs::read_to_string(fixture(&format!("{case}.sha256"))).unwrap();
        assert_eq!(canonical_sdl(&sdl).unwrap(), want, "{case}");
        assert_eq!(sdl_hash_str(&sdl).unwrap(), hash.trim(), "{case}");
    }
}

#[test]
fn order_descriptions_and_extensions_do_not_change_the_hash() {
    let hashes: Vec<String> = CASES
        .iter()
        .map(|c| {
            sdl_hash_str(&fs::read_to_string(fixture(&format!("{c}.graphql"))).unwrap()).unwrap()
        })
        .collect();
    assert!(hashes.iter().all(|h| h == &hashes[0]), "{hashes:?}");
}

#[test]
fn crlf_input_hashes_like_lf() {
    let sdl = fs::read_to_string(fixture("basic.graphql")).unwrap();
    assert_eq!(
        sdl_hash_str(&sdl.replace('\n', "\r\n")).unwrap(),
        sdl_hash_str(&sdl).unwrap()
    );
}

#[test]
fn a_renamed_field_changes_the_hash() {
    let sdl = fs::read_to_string(fixture("basic.graphql")).unwrap();
    let renamed = sdl.replace("title", "heading");
    assert_ne!(sdl_hash_str(&renamed).unwrap(), sdl_hash_str(&sdl).unwrap());
}

#[test]
fn invalid_sdl_is_an_error() {
    assert!(sdl_hash_str("type {").is_err());
}
