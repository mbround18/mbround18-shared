//! The trace route: a picture, given or made by any `mbr-imagegen` generator in a flat style,
//! traced into layered colour paths with `vtracer`.

use std::future::Future;

use bytes::Bytes;
use mbr_imagegen::{DynImageGenerator, GenerateRequest, ImageGenerator};

use crate::error::{Result, SvgError};
use crate::policy::VectorPolicy;
use crate::types::{
    Detail, PALETTE_RANGE, PolicyMode, Provenance, Route, SvgGeneratorInfo, SvgRequest,
    TraceRecord, VectorImage,
};
use crate::{CancellationToken, SvgGenerator, check_cancel, render_png, traced};

/// What the image model is asked for on top of the description, so its picture traces well.
pub const STYLE_SUFFIX: &str =
    "flat vector illustration, solid colours, clean shapes, no gradients, no texture, no text";

/// The largest picture the image model may return, in bytes.
const MAX_PICTURE_BYTES: u64 = 32 << 20;

/// How to trace a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TraceOptions {
    /// Most colours (2–64).
    pub palette: u16,
    /// How much to keep.
    pub detail: Detail,
    /// What the check does with refused content.
    pub policy: PolicyMode,
    /// The preview's size; the picture's own size when `None`.
    pub preview: Option<(u32, u32)>,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            palette: crate::DEFAULT_PALETTE,
            detail: Detail::Medium,
            policy: PolicyMode::Repair,
            preview: None,
        }
    }
}

impl TraceOptions {
    /// Sets the palette size.
    #[must_use]
    pub const fn palette(mut self, palette: u16) -> Self {
        self.palette = palette;
        self
    }

    /// Sets the detail level.
    #[must_use]
    pub const fn detail(mut self, detail: Detail) -> Self {
        self.detail = detail;
        self
    }

    /// Sets the policy mode.
    #[must_use]
    pub const fn policy(mut self, policy: PolicyMode) -> Self {
        self.policy = policy;
        self
    }

    /// Sets the preview size.
    #[must_use]
    pub const fn preview(mut self, width: u32, height: u32) -> Self {
        self.preview = Some((width, height));
        self
    }
}

/// The limits for each detail level (research R8): bytes and paths.
const fn limits(detail: Detail) -> (usize, usize) {
    match detail {
        Detail::Low => (300_000, 500),
        Detail::Medium => (1_000_000, 2_000),
        Detail::High => (3_000_000, 8_000),
    }
}

fn config(detail: Detail, palette: u16) -> vtracer::Config {
    let mut config = vtracer::Config::from_preset(vtracer::Preset::Poster);
    config.max_colors = Some(usize::from(palette));
    match detail {
        Detail::Low => {
            config.filter_speckle = 16;
            config.layer_difference = 32;
            config.length_threshold = 8.0;
            config.simplify = Some(2.0);
            config.path_precision = Some(1);
        }
        Detail::Medium => {
            config.filter_speckle = 6;
            config.layer_difference = 16;
            config.length_threshold = 4.0;
            config.simplify = Some(1.0);
            config.path_precision = Some(1);
        }
        Detail::High => {
            config.filter_speckle = 2;
            config.layer_difference = 8;
            config.length_threshold = 3.5;
            config.simplify = None;
            config.path_precision = Some(2);
        }
    }
    config
}

/// Traces a PNG or JPEG into a checked vector image. Runs on the calling thread; it takes
/// well under a second at 1024 px.
///
/// If the trace is over its detail level's limits it is retried once at the next lower level
/// (recorded in the provenance), then fails.
///
/// # Errors
/// [`SvgError::Invalid`] for a bad palette, or a picture that can't be decoded or is fully
/// transparent;
/// [`SvgError::TooComplex`] over the limits; [`SvgError::Cancelled`].
pub fn trace_picture(picture: &[u8], options: &TraceOptions) -> Result<VectorImage> {
    trace_with(picture, options, &vtracer::CancelToken::new())
}

fn trace_with(
    picture: &[u8],
    options: &TraceOptions,
    cancel: &vtracer::CancelToken,
) -> Result<VectorImage> {
    if !PALETTE_RANGE.contains(&options.palette) {
        return Err(SvgError::Invalid("palette"));
    }
    let span = tracing::info_span!(
        "svggen.trace",
        svggen.palette = options.palette,
        svggen.detail = tracing::field::Empty,
        svggen.paths = tracing::field::Empty,
    );
    let _entered = span.enter();
    let rgba = image::load_from_memory(picture)
        .map_err(|_| SvgError::Invalid("picture"))?
        .to_rgba8();
    // vtracer divides by zero when it has no visible pixel to work with.
    if rgba.pixels().all(|p| p.0[3] == 0) {
        return Err(SvgError::Invalid("picture"));
    }
    let (width, height) = rgba.dimensions();
    let colors = vtracer::ColorImage {
        pixels: rgba.into_raw(),
        width: width as usize,
        height: height as usize,
    };

    let mut detail = options.detail;
    let checked = loop {
        match trace_once(&colors, detail, options, cancel) {
            Err(SvgError::TooComplex { .. })
                if detail == options.detail && detail.lower().is_some() =>
            {
                detail = detail.lower().unwrap_or(detail);
            }
            other => break other?,
        }
    };

    span.record("svggen.detail", detail.as_str());
    span.record("svggen.paths", checked.paths);
    let (pw, ph) = options.preview.unwrap_or((width, height));
    let preview = render_png(&checked.svg, pw, ph)?;
    let mut provenance = Provenance::new(Route::Trace);
    provenance
        .models
        .push(format!("vtracer {}", vtracer_version()));
    provenance.removed = checked.removed;
    provenance.trace = Some(TraceRecord {
        palette: options.palette,
        detail,
        paths: checked.paths,
    });
    Ok(VectorImage::new(checked.svg, Some(preview), provenance))
}

fn trace_once(
    colors: &vtracer::ColorImage,
    detail: Detail,
    options: &TraceOptions,
    cancel: &vtracer::CancelToken,
) -> Result<crate::Checked> {
    let pipeline = config(detail, options.palette)
        .build()
        .map_err(|e| SvgError::BadOutput(format!("tracer: {e}")))?;
    let doc = pipeline
        .run_with_progress(colors, cancel, &mut |_| {})
        .map_err(|e| match e {
            vtracer::Error::Cancelled => SvgError::Cancelled,
            vtracer::Error::EmptyImage => SvgError::Invalid("picture"),
            other => SvgError::BadOutput(format!("tracer: {other}")),
        })?;
    let svg = vtracer::svg::SvgWriter::default().write(&doc);
    let (max_bytes, max_paths) = limits(detail);
    VectorPolicy::builder()
        .mode(options.policy)
        .max_bytes(max_bytes)
        .max_paths(max_paths)
        .max_depth(4)
        .max_elements(usize::MAX)
        .check(&svg)
}

const fn vtracer_version() -> &'static str {
    "1.0"
}

/// Makes vector images by tracing pictures: from a description through an image generator,
/// or from a picture you give it ([`trace_picture`]).
#[derive(Debug, Clone)]
pub struct TraceGenerator {
    images: DynImageGenerator,
}

impl TraceGenerator {
    /// A generator that asks `images` for its pictures.
    pub const fn builder(images: DynImageGenerator) -> TraceGeneratorBuilder {
        TraceGeneratorBuilder { images }
    }
}

/// Builds a [`TraceGenerator`].
#[derive(Debug)]
#[must_use]
pub struct TraceGeneratorBuilder {
    images: DynImageGenerator,
}

impl TraceGeneratorBuilder {
    /// The generator.
    #[must_use]
    pub fn finish(self) -> TraceGenerator {
        TraceGenerator {
            images: self.images,
        }
    }
}

/// The prompt sent to the image model.
fn picture_prompt(req: &SvgRequest) -> String {
    let mut prompt = req.prompt.trim().to_owned();
    for style in &req.style {
        prompt.push_str(", ");
        prompt.push_str(style.trim());
    }
    prompt.push_str(", ");
    prompt.push_str(STYLE_SUFFIX);
    prompt
}

impl SvgGenerator for TraceGenerator {
    fn describe(&self) -> SvgGeneratorInfo {
        let image = self.images.describe();
        SvgGeneratorInfo::new(
            "trace",
            vec![image.model_label, format!("vtracer {}", vtracer_version())],
        )
    }

    async fn health(&self) -> Result<()> {
        self.images.health().await.map_err(SvgError::from)
    }

    fn generate(
        &self,
        req: SvgRequest,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<VectorImage>> + Send {
        traced("generate", "trace", async move {
            req.validate()?;
            check_cancel(&cancel)?;
            let mut picture_req = GenerateRequest::new(
                picture_prompt(&req),
                req.width,
                req.height,
                MAX_PICTURE_BYTES,
            )
            .with_run_label(req.run_label.clone());
            picture_req.seed = req.seed;
            let picture = self.images.generate(picture_req, cancel.clone()).await?;
            check_cancel(&cancel)?;

            let options = TraceOptions::default()
                .palette(req.palette())
                .detail(req.detail)
                .policy(req.policy)
                .preview(req.width, req.height);
            let image_model = self.images.describe().model_label;
            let traced = trace_blocking(picture.bytes, options, cancel).await?;
            let mut image = traced;
            image.provenance.models.insert(0, image_model);
            image.provenance.seed_used = picture.seed_used;
            tracing::debug!(
                target: "svggen.trace",
                palette = options.palette,
                detail = image.provenance.trace.map_or("", |t| t.detail.as_str()),
                paths = image.provenance.trace.map_or(0, |t| t.paths),
                "traced"
            );
            Ok(image)
        })
    }
}

/// Traces on a blocking thread, cancelling the tracer when `cancel` fires.
async fn trace_blocking(
    picture: Bytes,
    options: TraceOptions,
    cancel: CancellationToken,
) -> Result<VectorImage> {
    let tracer_cancel = vtracer::CancelToken::new();
    let watcher = {
        let tracer_cancel = tracer_cancel.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            cancel.cancelled().await;
            tracer_cancel.cancel();
        })
    };
    let result =
        tokio::task::spawn_blocking(move || trace_with(&picture, &options, &tracer_cancel))
            .await
            .map_err(|_| SvgError::BadOutput("the tracer stopped unexpectedly".into()));
    watcher.abort();
    result?
}
