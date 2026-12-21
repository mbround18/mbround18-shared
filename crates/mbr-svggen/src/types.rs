//! Requests, documents and provenance.

use bytes::Bytes;

use crate::error::{Result, SvgError};

/// The longest description, in characters after trimming.
pub const MAX_PROMPT_CHARS: usize = 4_000;
/// The longest revision instruction, in characters after trimming.
pub const MAX_INSTRUCTION_CHARS: usize = 2_000;
/// The smallest and largest side, in pixels of the view box.
pub const SIDE_RANGE: std::ops::RangeInclusive<u32> = 16..=4_096;
/// The most style hints a request may carry.
pub const MAX_STYLES: usize = 8;
/// The longest style hint, in characters.
pub const MAX_STYLE_CHARS: usize = 100;
/// The range of authoring rounds.
pub const ROUNDS_RANGE: std::ops::RangeInclusive<u8> = 1..=8;
/// The authoring rounds when a request names none.
pub const DEFAULT_ROUNDS: u8 = 3;
/// The range of trace palette sizes.
pub const PALETTE_RANGE: std::ops::RangeInclusive<u16> = 2..=64;
/// The trace palette size when a request names none.
pub const DEFAULT_PALETTE: u16 = 16;

/// How much a trace keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Detail {
    /// Few, smooth paths.
    Low,
    /// The default.
    #[default]
    Medium,
    /// Many paths, close to the picture.
    High,
}

impl Detail {
    /// Its name: `low`, `medium` or `high`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// The next lower level, if any.
    #[must_use]
    pub const fn lower(self) -> Option<Self> {
        match self {
            Self::High => Some(Self::Medium),
            Self::Medium => Some(Self::Low),
            Self::Low => None,
        }
    }
}

/// What the vector-only check does with content it refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PolicyMode {
    /// Remove it and record what was removed.
    #[default]
    Repair,
    /// Refuse the document with [`SvgError::PolicyViolation`].
    Strict,
}

/// A vector image to make. Each route reads the options that apply to it and ignores the
/// rest: `rounds` for authoring; `palette` and `detail` for tracing.
#[derive(Clone)]
#[non_exhaustive]
pub struct SvgRequest {
    /// What to draw.
    pub prompt: String,
    /// View-box width, and the preview's width in pixels.
    pub width: u32,
    /// View-box height, and the preview's height in pixels.
    pub height: u32,
    /// Style hints ("flat", "line art", "isometric").
    pub style: Vec<String>,
    /// A seed, where the route uses one.
    pub seed: Option<u64>,
    /// Authoring rounds (default [`DEFAULT_ROUNDS`]).
    pub rounds: Option<u8>,
    /// Most colours a trace uses (default [`DEFAULT_PALETTE`]).
    pub palette: Option<u16>,
    /// How much a trace keeps.
    pub detail: Detail,
    /// What the check does with refused content.
    pub policy: PolicyMode,
    /// Convert text to paths, so the file needs no fonts.
    pub outline_text: bool,
    /// A label for spans and logs.
    pub run_label: String,
}

impl SvgRequest {
    /// A request with defaults: no style, no seed, default rounds, palette and detail, repair
    /// mode, text kept as text.
    pub fn new(prompt: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            prompt: prompt.into(),
            width,
            height,
            style: Vec::new(),
            seed: None,
            rounds: None,
            palette: None,
            detail: Detail::default(),
            policy: PolicyMode::default(),
            outline_text: false,
            run_label: String::new(),
        }
    }

    /// Adds a style hint.
    #[must_use]
    pub fn with_style(mut self, style: impl Into<String>) -> Self {
        self.style.push(style.into());
        self
    }

    /// Sets the seed.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Sets the authoring rounds.
    #[must_use]
    pub const fn with_rounds(mut self, rounds: u8) -> Self {
        self.rounds = Some(rounds);
        self
    }

    /// Sets the trace palette size.
    #[must_use]
    pub const fn with_palette(mut self, palette: u16) -> Self {
        self.palette = Some(palette);
        self
    }

    /// Sets the trace detail.
    #[must_use]
    pub const fn with_detail(mut self, detail: Detail) -> Self {
        self.detail = detail;
        self
    }

    /// Sets the policy mode.
    #[must_use]
    pub const fn with_policy(mut self, policy: PolicyMode) -> Self {
        self.policy = policy;
        self
    }

    /// Converts text to paths.
    #[must_use]
    pub const fn with_outline_text(mut self, on: bool) -> Self {
        self.outline_text = on;
        self
    }

    /// Sets the run label.
    #[must_use]
    pub fn with_run_label(mut self, label: impl Into<String>) -> Self {
        self.run_label = label.into();
        self
    }

    /// The authoring rounds to run.
    #[must_use]
    pub fn rounds(&self) -> u8 {
        self.rounds.unwrap_or(DEFAULT_ROUNDS)
    }

    /// The trace palette size to use.
    #[must_use]
    pub fn palette(&self) -> u16 {
        self.palette.unwrap_or(DEFAULT_PALETTE)
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`SvgError::Invalid`] naming the first bad field.
    pub fn validate(&self) -> Result<()> {
        check_text(&self.prompt, MAX_PROMPT_CHARS, "prompt")?;
        check_side(self.width, "width")?;
        check_side(self.height, "height")?;
        if self.style.len() > MAX_STYLES
            || self
                .style
                .iter()
                .any(|s| s.trim().is_empty() || s.chars().count() > MAX_STYLE_CHARS)
        {
            return Err(SvgError::Invalid("style"));
        }
        if !ROUNDS_RANGE.contains(&self.rounds()) {
            return Err(SvgError::Invalid("rounds"));
        }
        if !PALETTE_RANGE.contains(&self.palette()) {
            return Err(SvgError::Invalid("palette"));
        }
        Ok(())
    }
}

impl std::fmt::Debug for SvgRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SvgRequest")
            .field("prompt_chars", &self.prompt.chars().count())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("style", &self.style)
            .field("seed", &self.seed)
            .field("rounds", &self.rounds)
            .field("palette", &self.palette)
            .field("detail", &self.detail)
            .field("policy", &self.policy)
            .field("outline_text", &self.outline_text)
            .field("run_label", &self.run_label)
            .finish()
    }
}

/// A change to make to an existing document.
#[derive(Clone)]
#[non_exhaustive]
pub struct SvgRevision {
    /// The document to change.
    pub svg: SvgDocument,
    /// What to change ("make the sky warmer").
    pub instruction: String,
    /// The preview's width in pixels.
    pub width: u32,
    /// The preview's height in pixels.
    pub height: u32,
    /// Rounds after the change; the default 1 makes the change only.
    pub rounds: Option<u8>,
    /// What the check does with refused content.
    pub policy: PolicyMode,
    /// A label for spans and logs.
    pub run_label: String,
}

impl SvgRevision {
    /// A revision with one round, in repair mode.
    pub fn new(svg: SvgDocument, instruction: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            svg,
            instruction: instruction.into(),
            width,
            height,
            rounds: None,
            policy: PolicyMode::default(),
            run_label: String::new(),
        }
    }

    /// Sets the rounds.
    #[must_use]
    pub const fn with_rounds(mut self, rounds: u8) -> Self {
        self.rounds = Some(rounds);
        self
    }

    /// The rounds to run.
    #[must_use]
    pub fn rounds(&self) -> u8 {
        self.rounds.unwrap_or(1)
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`SvgError::Invalid`] naming the first bad field.
    pub fn validate(&self) -> Result<()> {
        check_text(&self.instruction, MAX_INSTRUCTION_CHARS, "instruction")?;
        check_side(self.width, "width")?;
        check_side(self.height, "height")?;
        if !ROUNDS_RANGE.contains(&self.rounds()) {
            return Err(SvgError::Invalid("rounds"));
        }
        Ok(())
    }
}

impl std::fmt::Debug for SvgRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SvgRevision")
            .field("svg_bytes", &self.svg.len())
            .field("instruction_chars", &self.instruction.chars().count())
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rounds", &self.rounds)
            .finish_non_exhaustive()
    }
}

fn check_text(text: &str, max: usize, field: &'static str) -> Result<()> {
    let n = text.trim().chars().count();
    if n == 0 || n > max {
        return Err(SvgError::Invalid(field));
    }
    Ok(())
}

fn check_side(side: u32, field: &'static str) -> Result<()> {
    if SIDE_RANGE.contains(&side) {
        Ok(())
    } else {
        Err(SvgError::Invalid(field))
    }
}

/// An SVG document that has passed the vector-only check. Only
/// [`VectorPolicy::check`](crate::VectorPolicy::check) makes one.
#[derive(Clone, PartialEq, Eq)]
pub struct SvgDocument(String);

impl SvgDocument {
    pub(crate) const fn new(svg: String) -> Self {
        Self(svg)
    }

    /// The document.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The document, owned.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    /// Its size in bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it is empty (never, for a checked document).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for SvgDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SvgDocument({} bytes)", self.0.len())
    }
}

impl std::fmt::Display for SvgDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What kind of thing the check removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RemovedKind {
    /// An element (and everything inside it).
    Element,
    /// An attribute.
    Attribute,
    /// A CSS declaration or at-rule.
    Css,
    /// A reference outside the document (`href`, `url()`).
    Reference,
    /// A document type declaration.
    Doctype,
}

/// One kind of content the check removed, and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Removed {
    /// What kind.
    pub kind: RemovedKind,
    /// Its name (`image`, `onload`, `@import`, `href`).
    pub name: String,
    /// How many times.
    pub count: u32,
}

impl Removed {
    /// One removal.
    pub fn new(kind: RemovedKind, name: impl Into<String>, count: u32) -> Self {
        Self {
            kind,
            name: name.into(),
            count,
        }
    }
}

/// Which route made an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Route {
    /// A language model wrote it.
    Author,
    /// A picture was traced.
    Trace,
    /// The in-memory generator.
    Mem,
}

impl Route {
    /// Its name: `author`, `trace` or `mem`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Trace => "trace",
            Self::Mem => "mem",
        }
    }
}

/// One authoring round.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RoundRecord {
    /// 1-based.
    pub round: u8,
    /// The critic's score from 1 to 10, or 0 when its answer was unusable; `None` when the
    /// round had no usable document.
    pub score: Option<f32>,
    /// Whether the round produced a usable document.
    pub usable: bool,
    /// The checked document's size.
    pub bytes: usize,
}

/// What a trace did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TraceRecord {
    /// Most colours allowed.
    pub palette: u16,
    /// The detail level actually used (lower than asked when the first trace was too complex).
    pub detail: Detail,
    /// Paths in the result.
    pub paths: usize,
}

/// Where an image came from.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Provenance {
    /// The route.
    pub route: Route,
    /// The models or generators used (author, critic, image model).
    pub models: Vec<String>,
    /// The authoring rounds, in order.
    pub rounds: Vec<RoundRecord>,
    /// The index into `rounds` of the round returned.
    pub best_round: Option<usize>,
    /// The seed actually used, if any.
    pub seed_used: Option<u64>,
    /// What the check removed from the returned document.
    pub removed: Vec<Removed>,
    /// What the trace did.
    pub trace: Option<TraceRecord>,
}

impl Provenance {
    /// Provenance for `route` with nothing else recorded.
    #[must_use]
    pub const fn new(route: Route) -> Self {
        Self {
            route,
            models: Vec::new(),
            rounds: Vec::new(),
            best_round: None,
            seed_used: None,
            removed: Vec::new(),
            trace: None,
        }
    }
}

/// A made vector image.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct VectorImage {
    /// The checked document.
    pub svg: SvgDocument,
    /// A PNG of it at the requested size, when the generator renders (feature `render`).
    pub preview_png: Option<Bytes>,
    /// Where it came from.
    pub provenance: Provenance,
}

impl VectorImage {
    /// An image.
    #[must_use]
    pub const fn new(svg: SvgDocument, preview_png: Option<Bytes>, provenance: Provenance) -> Self {
        Self {
            svg,
            preview_png,
            provenance,
        }
    }
}

/// What a generator says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SvgGeneratorInfo {
    /// The adapter: `author`, `trace`, `mem` or your own.
    pub adapter: &'static str,
    /// The models it uses, for provenance.
    pub models: Vec<String>,
}

impl SvgGeneratorInfo {
    /// A description.
    #[must_use]
    pub const fn new(adapter: &'static str, models: Vec<String>) -> Self {
        Self { adapter, models }
    }
}
