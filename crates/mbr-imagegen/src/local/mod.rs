//! In-process Z-Image-Turbo on a local GPU (feature `local`).
//!
//! [`LocalGenerator`] implements [`ImageGenerator`](crate::ImageGenerator) with the models
//! loaded in this process: no Python, no container, no network at run time. Build with
//! `local-cuda` (and `local-flash-attn` for fused attention) to run on an NVIDIA GPU; with
//! `local` alone it runs on the CPU, which is only practical for tests.
//!
//! The pieces that do not touch a GPU (size rules, tiling, the schedule, the weights reader,
//! error mapping) are built and tested on every machine.

pub(crate) mod convert;
pub(crate) mod errors;
pub(crate) mod generator;
#[cfg(feature = "models")]
pub mod models;
pub mod parts;
pub(crate) mod pipeline;
pub(crate) mod schedule;
pub(crate) mod settings;
pub(crate) mod tiles;
pub(crate) mod weights;
pub(crate) mod zimage;

pub use convert::{ConvertReport, convert_to_bf16};
pub use errors::LoadError;
pub use generator::{ADAPTER, LocalGenerator, LocalGeneratorBuilder, MODEL_LABEL};
pub use schedule::RefineStrength;
pub use settings::{MIN_SIZE, SIZE_STEP, TextEncoderMode};

/// A device error's first line, cut short, for [`LoadError::Device`].
#[cfg_attr(not(feature = "local-cuda"), allow(dead_code))]
pub(crate) fn redact_device(e: &candle_core::Error) -> String {
    crate::redact(e.to_string().lines().next().unwrap_or_default(), &[])
}
