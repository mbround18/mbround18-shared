//! The in-memory typst `World`: everything a render can see, and nothing else.
//!
//! - **Sources and files**: the template set's files, `/brand.json`,
//!   `/content.json` and `/logo.<ext>` when the brand has a logo.
//! - **Fonts**: the bundled Inter faces, then the brand's. System fonts are
//!   never searched and typst's embedded fonts are not compiled in.
//! - **Date**: `today()` is `Options.timestamp`, shifted by the offset a
//!   template asks for.
//!
//! No file system, no network, no packages: a package is
//! `PackageError::NotFound` and every other path `FileError::NotFound`.
//!
//! **No citations**: `bibliography` and `cite` are removed from the standard
//! library (and from `std`). Both accept a CSL style as inline bytes, which
//! typst parses with quick-xml, a parser with open advisories that
//! `deny.toml` accepts only because no caller input reaches it.

use std::collections::{BTreeSet, HashMap};

use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Binding, Bytes, Datetime, Duration, Module, Scope};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

pub(crate) struct RenderWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    brand_families: BTreeSet<String>,
    main: FileId,
    sources: HashMap<FileId, Source>,
    files: HashMap<FileId, Bytes>,
    timestamp: jiff::Timestamp,
}

/// A project-rooted file id for an absolute virtual path (`/content.json`).
pub(crate) fn file_id(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

pub(crate) struct WorldParts {
    pub(crate) main: String,
    pub(crate) sources: Vec<(String, String)>,
    pub(crate) files: Vec<(String, Vec<u8>)>,
    /// Font files: the family name to report if one cannot be parsed, the
    /// bytes, and whether it is the brand's (not bundled).
    pub(crate) fonts: Vec<(String, Vec<u8>, bool)>,
    pub(crate) timestamp: jiff::Timestamp,
}

pub(crate) enum WorldError {
    Path(String),
    Font(String),
}

impl RenderWorld {
    pub(crate) fn new(parts: WorldParts) -> Result<Self, WorldError> {
        let mut fonts = Vec::new();
        let mut brand_families = BTreeSet::new();
        for (family, data, from_brand) in parts.fonts {
            let before = fonts.len();
            fonts.extend(Font::iter(Bytes::new(data)));
            if fonts.len() == before {
                return Err(WorldError::Font(family));
            }
            if from_brand {
                brand_families.extend(fonts[before..].iter().map(|f| f.info().family.clone()));
            }
        }
        let id = |p: &str| file_id(p).ok_or_else(|| WorldError::Path(p.to_owned()));
        let main = id(&parts.main)?;
        let mut sources = HashMap::new();
        for (path, text) in parts.sources {
            let fid = id(&path)?;
            sources.insert(fid, Source::new(fid, text));
        }
        if !sources.contains_key(&main) {
            return Err(WorldError::Path(parts.main));
        }
        let mut files = HashMap::new();
        for (path, bytes) in parts.files {
            files.insert(id(&path)?, Bytes::new(bytes));
        }
        Ok(Self {
            library: LazyHash::new(sandboxed_library()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            brand_families,
            main,
            sources,
            files,
            timestamp: parts.timestamp,
        })
    }
}

impl RenderWorld {
    /// The families (as named inside the font files) of the brand's faces.
    pub(crate) const fn brand_families(&self) -> &BTreeSet<String> {
        &self.brand_families
    }
}

/// Standard-library names a template may not use: each one parses CSL (XML)
/// from bytes the template supplies.
const BLOCKED_GLOBALS: [&str; 2] = ["bibliography", "cite"];

/// typst's standard library without [`BLOCKED_GLOBALS`]. `Scope` has no
/// removal, so the global scope is rebuilt without them, and `std` is rebuilt
/// from the result so `std.bibliography` is gone too.
fn sandboxed_library() -> Library {
    let mut library = Library::default();
    let mut global = Scope::new();
    for (name, binding) in library.global.scope().iter() {
        if !BLOCKED_GLOBALS.contains(&name.as_str()) {
            global.bind(name.clone(), binding.clone());
        }
    }
    library.global = Module::new("global", global);
    library.std = Binding::detached(library.global.clone());
    library
}

fn refuse(id: FileId) -> FileError {
    match id.root() {
        VirtualRoot::Package(spec) => FileError::Package(PackageError::NotFound(spec.clone())),
        VirtualRoot::Project => FileError::NotFound(id.vpath().get_with_slash().into()),
    }
}

impl World for RenderWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        self.sources.get(&id).cloned().ok_or_else(|| refuse(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if let Some(bytes) = self.files.get(&id) {
            return Ok(bytes.clone());
        }
        self.sources
            .get(&id)
            .map(|s| Bytes::from_string(s.clone()))
            .ok_or_else(|| refuse(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        // Determinism: the caller's timestamp, never the clock. "Local" (no
        // offset) is UTC, since the sandbox has no time zone.
        let secs = offset.map_or(0.0, |o| o.seconds()).round();
        if !secs.is_finite() || secs.abs() > 48.0 * 3600.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let shifted = self
            .timestamp
            .checked_add(jiff::SignedDuration::from_secs(secs as i64))
            .ok()?;
        let date = shifted.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
        Datetime::from_ymd(
            i32::from(date.year()),
            u8::try_from(date.month()).ok()?,
            u8::try_from(date.day()).ok()?,
        )
    }
}
