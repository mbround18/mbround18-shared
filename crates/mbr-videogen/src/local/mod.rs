//! In-process LTX-Video on a local GPU (feature `local`).
//!
//! The pieces that do not touch a GPU (request rules, MP4 encoding, tiling, the weights'
//! layout) are built and tested on every machine.

mod encode;
mod input;
#[doc(hidden)]
pub mod ltx;
#[cfg(feature = "models")]
pub mod models;
mod pipeline;
mod settings;
mod variant;
mod worker;

pub use encode::{RgbFrame, default_bitrate, encode_mp4};
pub use input::prepare_image;
pub use mbr_imagegen::LoadError;
pub use settings::{
    DEFAULT_MAX_FRAMES, DEFAULT_MAX_PIXELS, FRAME_STEP, LONG_CLIP_FRAMES, MIN_FRAMES, MIN_SIDE,
    SIDE_STEP, is_frame_count, nearest_frame_counts, round_up_frames,
};
#[doc(hidden)]
pub use variant::Variant;
pub use variant::{
    MAX_FRAMES_13B, MAX_PIXELS_13B, MODEL_2B, MODEL_13B, PREVIEW_STEPS, WEIGHTS_FILE_13B,
};
#[allow(deprecated)]
pub use worker::MODEL;
pub use worker::{ADAPTER, LICENCE, LocalVideoGenerator, LocalVideoGeneratorBuilder};
