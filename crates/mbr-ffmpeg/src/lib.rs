//! Contained ffmpeg and ffprobe: probe an upload, refuse what doesn't fit,
//! plan an H.264 ladder, a poster and still-image renditions, and run them
//! with no shell, bounded output, hard timeouts and a kill on drop.
//!
//! The pure halves ([`probe`], [`plan`], [`location`]) turn ffprobe JSON and
//! [`Limits`] into decisions and argument vectors, and are tested without any
//! binary. [`Ffmpeg`] runs them.
//!
//! ```no_run
//! use std::path::Path;
//!
//! use mbr_ffmpeg::{Crop, Encoding, Ffmpeg, ImageSpec, Limits, plan, probe};
//!
//! # async fn demo() -> mbr_ffmpeg::Result<()> {
//! let ff = Ffmpeg::default(); // `ffmpeg` and `ffprobe` from PATH
//! let limits = Limits::default();
//! let encoding = Encoding::default();
//!
//! // A clip: probe, judge, plan, run, verify.
//! let input = Path::new("upload.mov");
//! let out = Path::new("out");
//! let media = probe::classify(ff.probe(input).await?, &limits)?;
//! let ladder = plan::ladder(&media, &limits, &encoding);
//! let done = ff.transcode(&ladder, input, out).await?;
//! let files: Vec<_> = done.outputs.iter().map(|(_, p)| p.clone()).collect();
//! ff.verify_outputs(&media, &files).await?;
//! ff.poster(&plan::poster(&media, &limits, &encoding), input, out).await?;
//!
//! // A still: an avatar from the whole picture.
//! let photo = Path::new("photo.jpg");
//! let size = ff.still_size(photo).await?;
//! let spec = ImageSpec::avatar();
//! if spec.fits(size) {
//!     ff.image(&plan::image(&spec, size, Crop::FULL, &encoding), photo, out).await?;
//! }
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

pub mod location;
pub mod plan;
pub mod probe;
pub mod run;
pub mod types;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;

pub use plan::{
    Ambience, Bed, Camera, Crop, Cue, Cut, Effect, Encoding, Entry, ImagePlan, ImageSpec, JoinPlan,
    LadderPlan, Line, MixPlan, PosterPlan, Rect, Rung, Size, Soundtrack,
};
pub use probe::{Media, Source, Video};
pub use run::{Ffmpeg, Image, Ladder, Measured, Poster, Timeouts, check_complete};
pub use types::{Failure, FailureCode, Limits, Probe, Result};
