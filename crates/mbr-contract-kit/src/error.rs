//! The kit's error type.

use std::path::PathBuf;

/// Errors from [`export_ts`](crate::export_ts) and the SDL helpers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading, writing or cleaning the output directory failed.
    #[error("i/o: {0}")]
    Io(#[from] std::io::Error),
    /// Names listed in `ExportConfig::required` were not exported (sorted).
    #[error("required types were not exported: {}", .0.join(", "))]
    MissingRequired(Vec<String>),
    /// A generated file mentions `bigint`; the export must map 64-bit integers to `number`.
    #[error("{} contains `bigint`", file.display())]
    BigIntEmitted {
        /// The offending file, relative to the output directory.
        file: PathBuf,
    },
    /// Two different Rust types would be written to the same file.
    #[error("{} would hold both {} and {}", file.display(), types[0], types[1])]
    FileCollision {
        /// The file, relative to the output directory.
        file: PathBuf,
        /// The two Rust type paths.
        types: [String; 2],
    },
    /// ts-rs failed, or the export configuration is invalid.
    #[error("ts export: {0}")]
    Ts(String),
    /// An SDL document does not parse.
    #[error("sdl: {0}")]
    Sdl(String),
}

/// `Result` with [`Error`].
pub type Result<T> = core::result::Result<T, Error>;
