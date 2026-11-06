//! `build::sdl_hash`: the cross-language `CONTRACT_SDL_HASH` pin (US3).
//!
//! The literal below is frozen and shared with 012 (`packages/contracts`). Changing it means the
//! canonical form changed: a breaking change for both sides.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::path::Path;

use mbr_graphql_axum::build::sdl_hash_to;
use mbr_graphql_axum::contract::ContractError;
use sha2::{Digest as _, Sha256};

const BASE_HASH: &str = "154a683f66177cb5b25ec85dd1d9142bf7d5aac6b61677b3d23eab61f5aacf9b";

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn hash(name: &str) -> (String, String) {
    let mut out = Vec::new();
    let hex = sdl_hash_to(fixture(name), &mut out).unwrap();
    (hex, String::from_utf8(out).unwrap())
}

#[test]
fn base_hash_is_the_frozen_literal_and_the_sha256_of_the_canonical_text() {
    let (hex, _) = hash("base.graphql");
    let canonical = std::fs::read(fixture("base.canonical.txt")).unwrap();
    let expected = Sha256::digest(&canonical)
        .iter()
        .fold(String::new(), |mut acc, b| {
            write!(acc, "{b:02x}").unwrap();
            acc
        });
    assert_eq!(hex, expected);
    assert_eq!(hex, BASE_HASH);
}

#[test]
fn reordering_keeps_the_hash_and_renaming_changes_it() {
    assert_eq!(hash("reordered.graphql").0, BASE_HASH);
    assert_ne!(hash("renamed.graphql").0, BASE_HASH);
}

#[test]
fn prints_cargo_directives() {
    let (hex, out) = hash("base.graphql");
    let path = fixture("base.graphql");
    assert_eq!(
        out,
        format!(
            "cargo:rerun-if-changed={}\ncargo:rustc-env=CONTRACT_SDL_HASH={hex}\n",
            path.display()
        )
    );
}

#[test]
fn missing_file_still_asks_cargo_to_rerun() {
    let mut out = Vec::new();
    let err = sdl_hash_to(fixture("absent.graphql"), &mut out).unwrap_err();
    assert!(matches!(err, ContractError::Read { .. }), "{err:?}");
    assert!(
        String::from_utf8(out)
            .unwrap()
            .starts_with("cargo:rerun-if-changed=")
    );
}
