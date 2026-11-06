//! `packages/contracts/src/contract-hash.ts` (written by the TypeScript `contract-hash` script)
//! equals the Rust hash of `schema.graphql`: both languages agree on the canonical form.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;

#[test]
fn typescript_hash_equals_rust_hash() {
    let pkg = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packages/contracts");
    let sdl = fs::read_to_string(pkg.join("schema.graphql")).unwrap();
    let ts = fs::read_to_string(pkg.join("src/contract-hash.ts")).unwrap();
    let rust = mbr_contract_kit::sdl_hash_str(&sdl).unwrap();
    assert_eq!(
        ts,
        format!("export const CONTRACT_SDL_HASH = \"{rust}\";\n")
    );
}
