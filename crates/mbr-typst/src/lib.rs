//! Sandboxed, deterministic Typst rendering.
//!
//! [`render_pdf`] compiles a caller's [`TemplateSet`] against a [`Brand`] and a
//! JSON `content` value and returns the PDF, the text of each page and,
//! optionally, one PNG per page. No typst type crosses the API.
//!
//! - **Data in, not types.** The template reads `/brand.json`, `/content.json`
//!   and `/logo.<ext>` with `json(...)` and `image(...)`.
//! - **Sandbox.** No packages, no host files, no system fonts: only the template
//!   set, those virtual files, the bundled Inter faces and the brand's fonts.
//! - **Determinism.** `today()` and the PDF date come from
//!   [`Options::timestamp`] and the PDF identifier from [`Options::ident`].
//!   Same inputs, same bytes.
//! - **Limits.** [`Options::max_pages`] is checked after layout, and
//!   [`Options::timeout`] bounds compilation, which runs on a worker thread.
//! - **Errors** carry the file and line, or the JSON pointer a template
//!   reports, and their `Display` never contains content values.
//!
//! Each call is a `typst.render` tracing span with `document`,
//! `templates.version`, `pages`, `duration_ms` and `outcome`.
//!
//! ```
//! use std::collections::BTreeMap;
//! use mbr_typst::{Brand, Options, TemplateSet, render_pdf};
//!
//! let templates = TemplateSet::new(
//!     BTreeMap::from([(
//!         "/note.typ".to_owned(),
//!         r#"#let c = json("/content.json")
//! = #c.title
//! Printed #datetime.today().display()."#
//!             .to_owned(),
//!     )]),
//!     BTreeMap::from([("note".to_owned(), "/note.typ".to_owned())]),
//!     "1",
//! )?;
//! let content = serde_json::json!({ "title": "Hello" });
//! let at = jiff::Timestamp::from_second(1_789_374_600).unwrap();
//! let rendered = render_pdf(&templates, &Brand::default(), "note", &content, &Options::at(at))?;
//! assert!(rendered.pdf.starts_with(b"%PDF-"));
//! assert!(rendered.pages[0].contains("Printed 2026-09-14"));
//! # Ok::<(), mbr_typst::RenderError>(())
//! ```
#![forbid(unsafe_code)]

mod brand;
mod error;
mod templates;
mod world;

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use typst::World as _;
use typst::WorldExt;
use typst::diag::{Severity, SourceDiagnostic};
use typst::foundations::{Datetime, Smart};
use typst::layout::{Frame, FrameItem};
use typst::visualize::{ExchangeFormat, RasterImage, SvgImage};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, Timestamp};

pub use brand::{Brand, Color, ColorError, FontFamily, Logo, LogoFormat};
pub use error::RenderError;
pub use templates::TemplateSet;
use world::{RenderWorld, WorldError, WorldParts};

/// The fonts always available to a render: Inter Regular and Bold (SIL OFL
/// 1.1, `fonts/OFL.txt`), by file name.
pub const BUNDLED_FONTS: &[(&str, &[u8])] = &[
    (
        "Inter-Regular.ttf",
        include_bytes!("../fonts/Inter-Regular.ttf"),
    ),
    ("Inter-Bold.ttf", include_bytes!("../fonts/Inter-Bold.ttf")),
];

/// How a render runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The document's moment: `today()` and the PDF date. Required, which is
    /// what makes the output deterministic.
    pub timestamp: jiff::Timestamp,
    /// A stable identifier for the PDF (a version id). Empty lets typst derive
    /// one from the title and author.
    pub ident: String,
    /// Refuse a document longer than this ([`RenderError::TooManyPages`]).
    pub max_pages: Option<usize>,
    /// Refuse a compilation slower than this ([`RenderError::Timeout`]).
    pub timeout: Option<Duration>,
    /// Also rasterise every page to PNG.
    pub png: Option<PngOptions>,
}

impl Options {
    /// Options at `timestamp`: no ident, no caps, no PNG.
    #[must_use]
    pub const fn at(timestamp: jiff::Timestamp) -> Self {
        Self {
            timestamp,
            ident: String::new(),
            max_pages: None,
            timeout: None,
            png: None,
        }
    }
}

/// How pages are rasterised.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PngOptions {
    /// Pixels per typographic point, in `0.25..=8.0`: `1.0` is 72 dpi.
    pub pixel_per_pt: f32,
}

impl Default for PngOptions {
    fn default() -> Self {
        Self { pixel_per_pt: 1.0 }
    }
}

/// A finished render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The PDF bytes.
    pub pdf: Vec<u8>,
    /// The text of each page, its text runs in layout order joined by spaces.
    pub pages: Vec<String>,
    /// One PNG per page when [`Options::png`] is set, otherwise empty.
    pub images: Vec<Vec<u8>>,
    /// The SHA-256 of `pdf`.
    pub sha256: [u8; 32],
    /// When the brand carries fonts: the other families text was laid out in
    /// (the bundled Inter standing in for glyphs the brand's fonts lack).
    pub fallbacks: Vec<String>,
}

/// Renders `document` (a key of the set's entries) with `brand` and `content`.
///
/// # Errors
///
/// [`RenderError`]: the document is unknown, an input is invalid, the logo or
/// a brand font cannot be decoded, the template fails, or a limit is hit.
pub fn render_pdf(
    templates: &TemplateSet,
    brand: &Brand,
    document: &str,
    content: &serde_json::Value,
    options: &Options,
) -> Result<Rendered, RenderError> {
    let span = tracing::info_span!(
        "typst.render",
        document,
        templates.version = templates.version(),
        pages = tracing::field::Empty,
        duration_ms = tracing::field::Empty,
        outcome = tracing::field::Empty,
    );
    let _guard = span.enter();
    let start = Instant::now();
    let result = render(templates, brand, document, content, options);
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    span.record("duration_ms", duration_ms);
    match &result {
        Ok(r) => {
            span.record("pages", r.pages.len());
            span.record("outcome", "ok");
        }
        Err(e) => {
            if let RenderError::TooManyPages { got, .. } = e {
                span.record("pages", got);
            }
            span.record("outcome", e.kind());
        }
    }
    // Keep a long-running service's memo cache bounded.
    typst::comemo::evict(10);
    result
}

fn render(
    templates: &TemplateSet,
    brand: &Brand,
    document: &str,
    content: &serde_json::Value,
    options: &Options,
) -> Result<Rendered, RenderError> {
    if let Some(png) = options.png
        && !(0.25..=8.0).contains(&png.pixel_per_pt)
    {
        return Err(RenderError::Input {
            message: "pixel_per_pt must be in 0.25..=8.0".to_owned(),
        });
    }
    brand.validate()?;
    let entry = templates
        .entry(document)
        .ok_or_else(|| RenderError::UnknownDocument(document.to_owned()))?;
    let world = build_world(templates, brand, entry, content, options.timestamp)?;
    let job = Job {
        world,
        entry: entry.to_owned(),
        options: options.clone(),
        brand_has_fonts: !brand.fonts.is_empty(),
    };
    match options.timeout {
        None => job.run(),
        Some(limit) => {
            // typst has no cancellation hook. On expiry the worker is
            // abandoned; typst's loop and call-depth limits make it end.
            let (tx, rx) = mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("typst-render".to_owned())
                .spawn(move || {
                    let _ = tx.send(job.run());
                })
                .map_err(|_| RenderError::Input {
                    message: "could not start the render thread".to_owned(),
                })?;
            rx.recv_timeout(limit)
                .unwrap_or(Err(RenderError::Timeout { limit }))
        }
    }
}

fn build_world(
    templates: &TemplateSet,
    brand: &Brand,
    entry: &str,
    content: &serde_json::Value,
    timestamp: jiff::Timestamp,
) -> Result<RenderWorld, RenderError> {
    let input = |message: &str| RenderError::Input {
        message: message.to_owned(),
    };
    let mut files = vec![
        (
            "/brand.json".to_owned(),
            serde_json::to_vec(brand).map_err(|_| input("the brand does not serialise"))?,
        ),
        (
            "/content.json".to_owned(),
            serde_json::to_vec(content).map_err(|_| input("the content does not serialise"))?,
        ),
    ];
    if let Some(logo) = &brand.logo {
        check_logo(logo)?;
        files.push((logo.format.path().to_owned(), logo.bytes.clone()));
    }
    let mut fonts: Vec<(String, Vec<u8>, bool)> = BUNDLED_FONTS
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec(), false))
        .collect();
    for family in &brand.fonts {
        if family.faces.is_empty() {
            return Err(RenderError::Font {
                family: family.name.clone(),
            });
        }
        for face in &family.faces {
            fonts.push((family.name.clone(), face.clone(), true));
        }
    }
    RenderWorld::new(WorldParts {
        main: entry.to_owned(),
        sources: templates
            .files()
            .iter()
            .map(|(p, s)| (p.clone(), s.clone()))
            .collect(),
        files,
        fonts,
        timestamp,
    })
    .map_err(|e| match e {
        WorldError::Path(p) => RenderError::template(&p, "unusable virtual path"),
        WorldError::Font(family) => RenderError::Font { family },
    })
}

fn check_logo(logo: &Logo) -> Result<(), RenderError> {
    let bytes = typst::foundations::Bytes::new(logo.bytes.clone());
    let ok = match logo.format {
        LogoFormat::Png => RasterImage::plain(bytes, ExchangeFormat::Png).is_ok(),
        LogoFormat::Jpeg => RasterImage::plain(bytes, ExchangeFormat::Jpg).is_ok(),
        LogoFormat::Svg => SvgImage::new(bytes).is_ok(),
    };
    if ok {
        Ok(())
    } else {
        Err(RenderError::Asset {
            path: logo.format.path().to_owned(),
        })
    }
}

/// Everything a render needs, owned, so it can move to a worker thread.
struct Job {
    world: RenderWorld,
    entry: String,
    options: Options,
    brand_has_fonts: bool,
}

impl Job {
    fn run(self) -> Result<Rendered, RenderError> {
        let doc = self.compile()?;
        let pages: Vec<String> = doc.pages().iter().map(|p| page_text(&p.frame)).collect();
        if let Some(limit) = self.options.max_pages
            && pages.len() > limit
        {
            return Err(RenderError::TooManyPages {
                limit,
                got: pages.len(),
            });
        }
        let pdf_options = PdfOptions {
            ident: if self.options.ident.is_empty() {
                Smart::Auto
            } else {
                Smart::Custom(self.options.ident.clone())
            },
            timestamp: Some(pdf_timestamp(self.options.timestamp)?),
            ..PdfOptions::default()
        };
        let pdf = typst_pdf::pdf(&doc, &pdf_options).map_err(|errors| self.diagnose(&errors))?;
        let sha256: [u8; 32] = Sha256::digest(&pdf).into();

        let images = match self.options.png {
            None => Vec::new(),
            Some(png) => {
                let render = typst_render::RenderOptions {
                    pixel_per_pt: f64::from(png.pixel_per_pt).into(),
                    render_bleed: false,
                };
                doc.pages()
                    .iter()
                    .map(|page| {
                        typst_render::render(page, &render)
                            .encode_png()
                            .map_err(|_| RenderError::template(&self.entry, "PNG encoding failed"))
                    })
                    .collect::<Result<_, _>>()?
            }
        };
        let fallbacks = if self.brand_has_fonts {
            let mut used = BTreeSet::new();
            for page in doc.pages() {
                families(&page.frame, &mut used);
            }
            let brand = self.world.brand_families();
            used.into_iter().filter(|f| !brand.contains(f)).collect()
        } else {
            Vec::new()
        };
        Ok(Rendered {
            pdf,
            pages,
            images,
            sha256,
            fallbacks,
        })
    }

    fn compile(&self) -> Result<PagedDocument, RenderError> {
        let result = typst::compile::<PagedDocument>(&self.world);
        let doc = result.output.map_err(|errors| self.diagnose(&errors))?;
        // With no system fonts, an unknown family silently falls back to
        // whatever is loaded. Refuse instead.
        for w in &result.warnings {
            if w.severity == Severity::Warning
                && let Some(family) = w.message.strip_prefix("unknown font family: ")
            {
                return Err(RenderError::Font {
                    family: family.to_owned(),
                });
            }
        }
        Ok(doc)
    }

    /// The first error as a [`RenderError`]: `Data` for a template's
    /// `"<pointer>: <problem>"` panic or assertion, `Template` otherwise.
    fn diagnose(&self, diags: &[SourceDiagnostic]) -> RenderError {
        let Some(d) = diags
            .iter()
            .find(|d| d.severity == Severity::Error)
            .or_else(|| diags.first())
        else {
            return RenderError::template(&self.entry, "compilation failed");
        };
        let message = d.message.to_string();
        if let Some((path, problem)) = data_problem(&message) {
            return RenderError::Data {
                path: path.to_owned(),
                message: problem.to_owned(),
            };
        }
        let located = d.span.id().and_then(|id| {
            let source = self.world.source(id).ok()?;
            let range = self.world.range(d.span)?;
            let (line, _) = source.lines().byte_to_line_column(range.start)?;
            Some((id.vpath().get_with_slash().to_string(), line + 1))
        });
        let (file, line) = located.unwrap_or_else(|| (self.entry.clone(), 0));
        RenderError::Template {
            file,
            line,
            message,
        }
    }
}

/// `"panicked with: /a/0/b: problem"` or `"assertion failed: /a: problem"`.
fn data_problem(message: &str) -> Option<(&str, &str)> {
    let payload = message
        .strip_prefix("panicked with: ")
        .or_else(|| message.strip_prefix("assertion failed: "))?;
    let (path, problem) = payload.split_once(": ")?;
    let pointer =
        path.starts_with('/') && !path.contains(char::is_whitespace) && !path.contains("//");
    (pointer && !problem.is_empty()).then_some((path, problem))
}

fn pdf_timestamp(ts: jiff::Timestamp) -> Result<Timestamp, RenderError> {
    let t = ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).datetime();
    // jiff's month, day, hour, minute and second are never negative.
    Datetime::from_ymd_hms(
        i32::from(t.year()),
        t.month().unsigned_abs(),
        t.day().unsigned_abs(),
        t.hour().unsigned_abs(),
        t.minute().unsigned_abs(),
        t.second().unsigned_abs(),
    )
    .map(Timestamp::new_utc)
    .ok_or_else(|| RenderError::Input {
        message: "the timestamp cannot be written as a PDF date".to_owned(),
    })
}

fn page_text(frame: &Frame) -> String {
    let mut out = String::new();
    walk_text(frame, &mut out);
    out
}

fn walk_text(frame: &Frame, out: &mut String) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => walk_text(&group.frame, out),
            FrameItem::Text(text) => {
                let t = text.text.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(t);
                }
            }
            _ => {}
        }
    }
}

fn families(frame: &Frame, out: &mut BTreeSet<String>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(group) => families(&group.frame, out),
            FrameItem::Text(text) => {
                out.insert(text.font.font().info().family.clone());
            }
            _ => {}
        }
    }
}
