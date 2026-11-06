//! The `export-schema` subcommand: write the SDL and exit before anything starts.

use std::io::Write;
use std::path::PathBuf;

use crate::fs::{normalise, write_atomic};
use crate::{GraphqlError, Result};

/// `<bin> export-schema [--out <PATH>]`. Flatten it into your clap `Command` enum and handle
/// it before binding a listener or connecting to anything.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct ExportSchemaArgs {
    /// Write the SDL here (parent directories are created) instead of stdout.
    #[arg(long, value_name = "PATH")]
    pub out: Option<PathBuf>,
}

/// Write `sdl` to `--out` atomically, or to stdout. LF endings, one trailing newline.
///
/// # Errors
/// [`GraphqlError::Io`] when the file or stdout cannot be written.
pub fn run_export(sdl: &str, args: &ExportSchemaArgs) -> Result<()> {
    args.out.as_ref().map_or_else(
        || run_export_to(sdl, &mut std::io::stdout().lock()),
        |path| {
            write_atomic(path, &normalise(sdl)).map_err(|source| GraphqlError::Io {
                path: path.clone(),
                source,
            })
        },
    )
}

/// Write `sdl` (normalised as in [`run_export`]) to `out`.
///
/// # Errors
/// [`GraphqlError::Io`] (path `-`) when `out` fails.
pub fn run_export_to(sdl: &str, out: &mut impl Write) -> Result<()> {
    out.write_all(normalise(sdl).as_bytes())
        .and_then(|()| out.flush())
        .map_err(|source| GraphqlError::Io {
            path: PathBuf::from("-"),
            source,
        })
}
