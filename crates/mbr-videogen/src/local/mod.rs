//! In-process LTX-Video on a local GPU (feature `local`).
//!
//! The pieces that do not touch a GPU (request rules, MP4 encoding, tiling, the weights'
//! layout) are built and tested on every machine.

mod encode;
mod input;
mod ltx;
mod pipeline;
mod settings;
mod worker;

pub use encode::{RgbFrame, default_bitrate, encode_mp4};
