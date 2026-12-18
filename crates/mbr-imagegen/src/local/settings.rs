//! Settings for the local generator and the size rules it enforces before any GPU work.

use std::path::PathBuf;

use crate::GenerateError;

/// The smallest side the local generator accepts, in pixels.
pub const MIN_SIZE: u32 = 256;
/// Sizes must be a multiple of this, in pixels (VAE scale 8 × patch size 2).
pub const SIZE_STEP: u32 = 16;

/// Where the text encoder lives between requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum TextEncoderMode {
    /// Kept loaded beside the image models. Fastest; needs a GPU larger than 24 GB.
    Resident,
    /// Loaded for each description that is not in the encoding cache, then freed. Fits a 24 GB
    /// GPU beside the image models; costs about 5 s per new description.
    #[default]
    PerRequest,
}

/// Everything [`LocalGenerator`](crate::LocalGenerator) needs, with the spike's defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalSettings {
    pub(crate) model_dir: PathBuf,
    pub(crate) steps: u32,
    pub(crate) max_size: u32,
    pub(crate) text_encoder: TextEncoderMode,
    pub(crate) encoding_cache: usize,
    pub(crate) device: usize,
    /// Decode tile side in latent pixels (8 image pixels each); overlap is a quarter of it.
    pub(crate) decode_tile: usize,
}

impl LocalSettings {
    pub(crate) const fn new(model_dir: PathBuf) -> Self {
        Self {
            model_dir,
            steps: 9,
            max_size: 1280,
            text_encoder: TextEncoderMode::PerRequest,
            encoding_cache: 32,
            device: 0,
            decode_tile: 64,
        }
    }
}

/// `width` × `height` is usable: both multiples of [`SIZE_STEP`], between [`MIN_SIZE`] and
/// `max`.
///
/// # Errors
/// `GenerateError::Invalid("size")` otherwise.
pub(crate) fn validate_size(width: u32, height: u32, max: u32) -> Result<(), GenerateError> {
    let ok = |v: u32| v.is_multiple_of(SIZE_STEP) && (MIN_SIZE..=max).contains(&v);
    if ok(width) && ok(height) {
        Ok(())
    } else {
        Err(GenerateError::Invalid("size"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_checked_before_gpu_work() {
        for (w, h) in [
            (1024, 1024),
            (256, 256),
            (1280, 768),
            (768, 1280),
            (512, 1280),
        ] {
            assert_eq!(validate_size(w, h, 1280), Ok(()), "{w}x{h}");
        }
        for (w, h) in [
            (1000, 1024),
            (255, 512),
            (240, 512),
            (1296, 1024),
            (1024, 0),
        ] {
            assert_eq!(
                validate_size(w, h, 1280),
                Err(GenerateError::Invalid("size")),
                "{w}x{h}"
            );
        }
    }

    #[test]
    fn defaults_match_the_spec() {
        let s = LocalSettings::new(PathBuf::from("m"));
        assert_eq!(
            (s.steps, s.max_size, s.encoding_cache, s.device),
            (9, 1280, 32, 0)
        );
        assert_eq!(s.text_encoder, TextEncoderMode::PerRequest);
        assert_eq!(s.decode_tile, 64);
    }
}
