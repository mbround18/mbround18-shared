//! `mbr.toml`: what was generated, from which inputs, and the hash of every generator-owned file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::Date;

use crate::spec::{Capability, Kind, License, MbrSource, ProjectSpec, Versions};
use crate::{Error, Result};

/// The manifest file name at the project root.
pub const FILE: &str = "mbr.toml";

/// `[project]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSection {
    /// Project name.
    pub name: String,
    /// Kind.
    pub kind: Kind,
    /// Capabilities, implied ones included.
    #[serde(default)]
    pub with: BTreeSet<Capability>,
    /// Licence.
    pub license: License,
    /// `<mbr version>+<template revision>`.
    pub template_set: String,
    /// `--mbr-source` as given (`git`, `crates-io`, `git=URL@TAG`, `path=DIR`).
    pub mbr_source: String,
    /// Generation date.
    pub date: Date,
    /// Whether `rust-toolchain.toml` was written.
    #[serde(default)]
    pub pin_toolchain: bool,
}

/// The whole `mbr.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// `[project]`.
    pub project: ProjectSection,
    /// `[versions]`.
    pub versions: Versions,
    /// `[files]`: path → `sha256:<hex>` for generator-owned files.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

/// `sha256:<hex>` of `bytes`.
#[must_use]
pub fn hash(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

/// The `template_set` value for the embedded set at `revision`.
#[must_use]
pub fn template_set_id(revision: u32) -> String {
    format!("{}+{revision}", crate::MBR_VERSION)
}

impl Manifest {
    /// A manifest for `spec` with no files recorded yet.
    #[must_use]
    pub fn new(spec: &ProjectSpec, revision: u32) -> Self {
        Self {
            project: ProjectSection {
                name: spec.name.clone(),
                kind: spec.kind,
                with: spec.with.clone(),
                license: spec.license,
                template_set: template_set_id(revision),
                mbr_source: spec.mbr.to_string(),
                date: spec.date,
                pin_toolchain: spec.pin_toolchain,
            },
            versions: spec.versions.clone(),
            files: BTreeMap::new(),
        }
    }

    /// Read `dir/mbr.toml`.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when it cannot be read, [`Error::Manifest`] when it does not parse.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
        toml::from_str(&text).map_err(|e| Error::Manifest {
            path,
            reason: e.to_string(),
        })
    }

    /// The manifest as TOML text.
    ///
    /// # Errors
    ///
    /// [`Error::Manifest`] when it cannot be serialised (never for valid values).
    pub fn to_toml(&self) -> Result<String> {
        let body = toml::to_string_pretty(self).map_err(|e| Error::Manifest {
            path: FILE.into(),
            reason: e.to_string(),
        })?;
        Ok(format!(
            "# Written by `mbr`. `mbr sync` compares generator-owned files with these hashes;\n# edit [project] with `mbr add` / `mbr upgrade` rather than by hand.\n\n{body}"
        ))
    }

    /// Write `dir/mbr.toml` atomically.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] or [`Error::Manifest`].
    pub fn save(&self, dir: &Path) -> Result<()> {
        crate::plan::write_atomic(&dir.join(FILE), self.to_toml()?.as_bytes())
    }

    /// The spec this manifest was generated from.
    ///
    /// # Errors
    ///
    /// [`Error::Manifest`] when `mbr_source` does not parse, or the spec no longer validates.
    pub fn spec(&self) -> Result<ProjectSpec> {
        let bad = |reason: String| Error::Manifest {
            path: FILE.into(),
            reason,
        };
        let mbr: MbrSource = self
            .project
            .mbr_source
            .parse()
            .map_err(|e: Error| bad(e.to_string()))?;
        ProjectSpec {
            name: self.project.name.clone(),
            kind: self.project.kind,
            with: self.project.with.clone(),
            license: self.project.license,
            versions: self.versions.clone(),
            mbr,
            date: self.project.date,
            pin_toolchain: self.project.pin_toolchain,
        }
        .validate()
        .map_err(|e| bad(e.to_string()))
    }
}
