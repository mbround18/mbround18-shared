//! Template sets: the reviewed files a render may use.
//!
//! Templates are the caller's: load them from disk, embed them, or fetch them
//! from a release registry, and keep every released version if old documents
//! must re-render exactly. Inside the sandbox each file keeps its absolute
//! virtual path, so `/main.typ` can `#import "/parts/blocks.typ"`.

use std::collections::BTreeMap;

use crate::RenderError;

/// Paths the crate serves itself; a template set cannot claim them.
const RESERVED: &[&str] = &["/brand.json", "/content.json"];

/// One version of a caller's templates: files by absolute virtual path, and
/// the entry file for each document type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSet {
    files: BTreeMap<String, String>,
    entries: BTreeMap<String, String>,
    version: String,
}

impl TemplateSet {
    /// Checks and builds a set.
    ///
    /// - Every path is absolute (`/main.typ`), with no `.`, `..` or empty segment.
    /// - No path is `/brand.json`, `/content.json` or `/logo.*`, which the crate serves.
    /// - No path ends in `.csl` or `.xml` (any case). typst parses those with
    ///   quick-xml, which carries open advisories; refusing them keeps caller
    ///   input away from that parser.
    /// - Each entry value is a key of `files`, and `version` is not empty.
    ///
    /// # Errors
    ///
    /// [`RenderError::Template`] naming the offending path (line 0).
    pub fn new(
        files: BTreeMap<String, String>,
        entries: BTreeMap<String, String>,
        version: impl Into<String>,
    ) -> Result<Self, RenderError> {
        let version = version.into();
        if version.trim().is_empty() {
            return Err(RenderError::template(
                "",
                "the template set version is empty",
            ));
        }
        for path in files.keys() {
            check_path(path)?;
        }
        for (document, entry) in &entries {
            if !files.contains_key(entry) {
                return Err(RenderError::template(
                    entry,
                    format!("entry for {document} is not a file of the set"),
                ));
            }
        }
        Ok(Self {
            files,
            entries,
            version,
        })
    }

    /// The set's version, as the caller named it.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The document types this set can render.
    pub fn documents(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// The entry file for a document type.
    #[must_use]
    pub fn entry(&self, document: &str) -> Option<&str> {
        self.entries.get(document).map(String::as_str)
    }

    pub(crate) const fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }
}

fn check_path(path: &str) -> Result<(), RenderError> {
    let refuse = |why: &str| Err(RenderError::template(path, why));
    let Some(rest) = path.strip_prefix('/') else {
        return refuse("template paths are absolute virtual paths (/main.typ)");
    };
    if rest
        .split('/')
        .any(|s| s.is_empty() || s == "." || s == ".." || s.contains('\\'))
    {
        return refuse("template paths have no empty, . or .. segments");
    }
    let lower = path.to_ascii_lowercase();
    let ext = std::path::Path::new(path).extension();
    if ext.is_some_and(|e| e.eq_ignore_ascii_case("csl") || e.eq_ignore_ascii_case("xml")) {
        return refuse("CSL and XML files are not accepted");
    }
    if RESERVED.contains(&lower.as_str()) || lower.starts_with("/logo.") {
        return refuse("this path is served by mbr-typst");
    }
    Ok(())
}
