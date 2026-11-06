//! Build-script helper: hash the committed SDL into `CONTRACT_SDL_HASH`.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::contract::{CanonicalSdl, ContractError, Side};

/// Read the SDL at `path`, print `cargo:rerun-if-changed=<path>` and
/// `cargo:rustc-env=CONTRACT_SDL_HASH=<hex>` on stdout, and return the hex.
///
/// ```no_run
/// // In build.rs's `main`:
/// if let Err(e) = mbr_graphql_axum::build::sdl_hash("../../packages/contracts/schema.graphql") {
///     eprintln!("{e}");
///     std::process::exit(1);
/// }
/// ```
///
/// # Errors
/// [`ContractError::Read`] when the file is missing, [`ContractError::Parse`] when it does not
/// parse, [`ContractError::Write`] when stdout fails.
pub fn sdl_hash(path: impl AsRef<Path>) -> Result<String, ContractError> {
    sdl_hash_to(path, &mut std::io::stdout().lock())
}

/// [`sdl_hash`] writing the cargo directives to `out`.
///
/// # Errors
/// As [`sdl_hash`].
pub fn sdl_hash_to(path: impl AsRef<Path>, out: &mut impl Write) -> Result<String, ContractError> {
    let path = path.as_ref();
    let stdout_err = |source| ContractError::Write {
        path: PathBuf::from("-"),
        source,
    };
    // First, so a missing file still re-runs the build script once it appears.
    writeln!(out, "cargo:rerun-if-changed={}", path.display()).map_err(stdout_err)?;
    let sdl = std::fs::read_to_string(path).map_err(|source| ContractError::Read {
        path: path.to_path_buf(),
        source,
        hint: "export the schema first (`<bin> export-schema --out <path>`)".to_owned(),
    })?;
    let hex = CanonicalSdl::parse_as(&sdl, Side::Expected)?.hash_hex();
    writeln!(out, "cargo:rustc-env=CONTRACT_SDL_HASH={hex}").map_err(stdout_err)?;
    Ok(hex)
}
