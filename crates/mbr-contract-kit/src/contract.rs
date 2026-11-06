//! The canonical SDL and its hash: one implementation, shared with `mbr-graphql-axum`.

pub use mbr_graphql_axum::build::sdl_hash;
pub use mbr_graphql_axum::contract::{
    CanonicalSdl, ContractError, assert_sdl_matches, bless_or_assert,
};

use crate::{Error, Result};

/// The canonical form of `sdl`, as sorted fact lines ending in `\n`.
///
/// The rules are in `specs/010-graphql-flags/contracts/schema-export.md`. This is the text
/// `CONTRACT_SDL_HASH` hashes, on the Rust side (`build::sdl_hash`) and in
/// `@mbround18/contracts` (`canonicalSdl`).
///
/// # Errors
/// [`Error::Sdl`] when `sdl` does not parse.
pub fn canonical_sdl(sdl: &str) -> Result<String> {
    parse(sdl).map(|c| c.text())
}

/// Lowercase hex SHA-256 of [`canonical_sdl`]: the `CONTRACT_SDL_HASH` of `sdl`.
///
/// # Errors
/// [`Error::Sdl`] when `sdl` does not parse.
pub fn sdl_hash_str(sdl: &str) -> Result<String> {
    parse(sdl).map(|c| c.hash_hex())
}

fn parse(sdl: &str) -> Result<CanonicalSdl> {
    // CRLF and LF documents canonicalise alike.
    CanonicalSdl::parse(&sdl.replace("\r\n", "\n")).map_err(|e| Error::Sdl(e.to_string()))
}
