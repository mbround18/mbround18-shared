//! Model files in one place: the Hugging Face hub cache, with pinned manifests, verified
//! downloads, import, listing and removal.
//!
//! The store *is* a Hugging Face hub cache (`~/.cache/huggingface/hub`, or wherever
//! `HF_HUB_CACHE` / `HF_HOME` point), so files other tools downloaded are used in place and
//! files this crate downloads are visible to them. Beside it, in `$HF_HOME/mbr`, the crate
//! keeps its own records: the [`Manifest`] of each entry, verification stamps, last use and
//! in-use locks.
//!
//! A [`Manifest`] names an entry's source and pinned revision, and every file's size and
//! SHA-256. No file is handed out until it matches: [`Store::open`] checks sizes and either
//! a stamp from an earlier hash or the hash itself. Entries are of four [`Kind`]s: models,
//! derived files (a converted copy, recorded with its source files and converter),
//! adapters (`LoRA`s, with their base model and defaults) and assets (fonts and other small
//! pinned files). Entries without a Hugging Face repository live under
//! `models--local--<name>`.
//!
//! Features, none on by default:
//!
//! - `download`: [`Store::ensure`] fetches what is missing over HTTPS: resumable,
//!   cancellable, one download per blob across processes (the cache's own lock files),
//!   refused when the disk is too full, with [`Progress`] reports. `Manifest::pin` makes a
//!   manifest from a repository. Tokens (`HF_TOKEN` or the token file) only go to the
//!   endpoint's host.
//!
//! Without `download` the store is offline: open, list, verify, remove, import and views
//! all work.
//!
//! Spans: `models.ensure`, `models.download`, `models.verify`, `models.import` and
//! `models.remove`. None records a URL, a header or a token. The crate initialises no
//! subscriber.
//!
//! # Wiring example
//!
//! ```
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), mbr_models::ModelsError> {
//! use mbr_models::{Import, Kind, Manifest, Store};
//!
//! # let tmp = tempfile::tempdir().unwrap();
//! # let (hub, records, files) = (tmp.path().join("hub"), tmp.path().join("mbr"), tmp.path().join("files"));
//! # std::fs::create_dir_all(&files).unwrap();
//! # std::fs::write(files.join("font.ttf"), b"not really a font").unwrap();
//! let store = Store::builder().hub(&hub).records(&records).finish()?;
//!
//! // A manifest for files already on disk, then adopt them (hard links, no network).
//! let manifest = Manifest::from_dir("display-font", Kind::Asset, &files).await?;
//! store.import(&manifest, &files, Import::Link).await?;
//!
//! // Later, anywhere: a verified folder, held in use until dropped.
//! let installed = store.open(&manifest).await?;
//! assert!(installed.file("font.ttf").is_some());
//! # Ok(()) }
//! ```

#![forbid(unsafe_code)]

#[cfg(feature = "download")]
mod download;
mod error;
mod import;
mod kinds;
mod layout;
mod lock;
mod manifest;
mod progress;
mod store;
mod verify;

#[cfg(feature = "download")]
pub use download::SPACE_MARGIN;
pub use error::{ModelsError, Result};
pub use import::{Import, ImportReport};
pub use kinds::{MAX_SAFETENSORS_HEADER, safetensors_metadata};
pub use layout::{Env, Folders, ProcessEnv, relative_blob_link};
pub use manifest::{Adapter, Converter, Derived, Kind, Manifest, ModelFile, Source};
pub use progress::{Fetch, Phase, Progress};
pub use store::{FreeSpace, Installed, Listing, State, Store, StoreBuilder, VerifyReport};

#[cfg(all(doctest, feature = "download"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
