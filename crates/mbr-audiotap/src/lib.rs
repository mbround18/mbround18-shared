#![doc = include_str!("../README.md")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "sample counts, levels and rates are far smaller than the types they pass through"
)]

mod analysis;
mod compare;
mod error;
mod listen;
#[cfg(feature = "mem")]
mod mem;
#[cfg(feature = "pipewire")]
mod pipewire;
mod policy;
mod samples;
#[cfg(feature = "spectrogram")]
mod spectrogram;
mod stream;

pub use analysis::{Analysis, Bands, Pitch, analyse};
pub use compare::{COMPARE_RATE, Comparison, Verdict, compare};
pub use error::{Error, Result};
pub use listen::{AudioTap, Heard, MAX_LISTEN, Recording, listen};
#[cfg(feature = "mem")]
pub use mem::MemTap;
#[cfg(feature = "pipewire")]
pub use pipewire::{PipeWire, parse_streams};
pub use policy::{CALL_APPS, Permit, Policy, Target};
pub use samples::Samples;
#[cfg(feature = "spectrogram")]
pub use spectrogram::spectrogram_png;
pub use stream::{Device, State, Stream};
