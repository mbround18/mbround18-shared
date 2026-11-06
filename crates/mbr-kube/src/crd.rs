//! CRD YAML output for `#[derive(CustomResource)]` types, and a clap group to wire it into a
//! binary's `crd` subcommand.
//!
//! Commit the output next to the code and assert in a test that it still matches
//! [`print_yaml`] byte for byte; the guide's "CRD generation" section has the pattern.

use std::io::Write;
use std::path::{Path, PathBuf};

use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;

use crate::{Error, Result};

/// A function returning a CRD, i.e. `<K as kube::CustomResourceExt>::crd`.
pub type CrdFn = fn() -> CustomResourceDefinition;

/// YAML for `K`'s CRD.
///
/// # Errors
/// [`Error::Serde`] if the CRD does not serialise (not expected for derived CRDs).
pub fn print_yaml<K: kube::CustomResourceExt>() -> Result<String> {
    to_yaml(&K::crd())
}

fn to_yaml(crd: &CustomResourceDefinition) -> Result<String> {
    serde_saphyr::to_string(crd).map_err(|e| Error::Serde(serde::ser::Error::custom(e)))
}

/// The conventional file name, `<plural>.<group>.yaml` (the CRD's `metadata.name` + `.yaml`).
#[must_use]
pub fn file_name(crd: &CustomResourceDefinition) -> String {
    format!("{}.{}.yaml", crd.spec.names.plural, crd.spec.group)
}

/// Write each CRD to `dir/<plural>.<group>.yaml`, creating `dir`. Returns the paths written.
///
/// # Errors
/// [`Error::Io`] or [`Error::Serde`].
pub fn write_all(dir: &Path, crds: &[CrdFn]) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    crds.iter()
        .map(|crd| {
            let crd = crd();
            let path = dir.join(file_name(&crd));
            std::fs::write(&path, to_yaml(&crd)?)?;
            Ok(path)
        })
        .collect()
}

/// `--out DIR` for a `crd` subcommand: write files into `DIR`, or print to stdout.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct CrdArgs {
    /// Write CRDs into this directory as `<plural>.<group>.yaml` instead of printing them.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
}

impl CrdArgs {
    /// Print to stdout (documents separated by `---`) or write into `--out`.
    ///
    /// # Errors
    /// As [`write_all`], or a failed stdout write.
    pub fn run(&self, crds: &[CrdFn]) -> Result<()> {
        self.run_to(crds, &mut std::io::stdout().lock())
    }

    /// [`Self::run`] printing to `w` instead of stdout.
    ///
    /// # Errors
    /// As [`Self::run`].
    pub fn run_to(&self, crds: &[CrdFn], w: &mut impl Write) -> Result<()> {
        if let Some(dir) = &self.out {
            for path in write_all(dir, crds)? {
                tracing::info!(path = %path.display(), "wrote crd");
            }
            return Ok(());
        }
        for (i, crd) in crds.iter().enumerate() {
            if i > 0 {
                w.write_all(b"---\n")?;
            }
            w.write_all(to_yaml(&crd())?.as_bytes())?;
        }
        w.flush()?;
        Ok(())
    }
}
