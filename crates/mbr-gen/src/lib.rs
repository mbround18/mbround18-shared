//! Project generator engine for `mbr`: a [`ProjectSpec`] rendered through a [`TemplateSet`]
//! into files, an [`mbr.toml`](manifest) ownership manifest, and [`FilePlan`]s for `new`,
//! `sync` and `add`.
//!
//! The binary is `apps/mbr`; this crate does no terminal I/O and no network access.
#![forbid(unsafe_code)]

mod edit;
mod error;
pub mod manifest;
pub mod plan;
pub mod render;
mod spec;
mod sync;
pub mod templates;

pub use edit::{Addition, add};
pub use error::{Error, Result};
pub use manifest::Manifest;
pub use plan::{Action, FilePlan, PlannedFile, apply, plan_new};
pub use render::{Rendered, render};
pub use spec::{
    Capability, Kind, License, MBR_GIT_URL, MBR_VERSION, MbrSource, ProjectSpec, Versions,
    validate_name,
};
pub use sync::{adopt, plan_sync};
pub use templates::{Owner, TemplateSet};
