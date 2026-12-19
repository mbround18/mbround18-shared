//! The input picture for image→video: decoded, centre-cropped to the clip's aspect and resized
//! to the clip's size (research R4).

use std::io::Cursor;

use image::imageops::{self, FilterType};
use image::{ImageReader, RgbImage};

use super::settings::MIN_SIDE;
use crate::{Result, VideoError};

/// Decodes a PNG or JPEG, crops its centre to the `width` : `height` aspect and resizes it
/// (Lanczos3) to `width` × `height`. Returns RGB8, `width × height × 3` bytes. The same
/// input gives the same bytes.
///
/// # Errors
/// [`VideoError::BadOutput`] when `image` is not a picture (its bytes are never echoed);
/// [`VideoError::Invalid`] with `"input picture"` when its shorter side is under 256 pixels.
pub fn prepare_image(image: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let not_a_picture = || VideoError::BadOutput("input is not a picture".to_owned());
    let reader = || {
        ImageReader::new(Cursor::new(image))
            .with_guessed_format()
            .map_err(|_| not_a_picture())
    };
    let (src_w, src_h) = reader()?.into_dimensions().map_err(|_| not_a_picture())?;
    if src_w.min(src_h) < MIN_SIDE {
        return Err(VideoError::Invalid("input picture"));
    }
    if width == 0 || height == 0 {
        return Err(VideoError::Invalid("size"));
    }
    let rgb = reader()?.decode().map_err(|_| not_a_picture())?.into_rgb8();
    let (x, y, crop_w, crop_h) = centre_crop(src_w, src_h, width, height);
    let cropped: RgbImage = imageops::crop_imm(&rgb, x, y, crop_w, crop_h).to_image();
    let sized = if (crop_w, crop_h) == (width, height) {
        cropped
    } else {
        imageops::resize(&cropped, width, height, FilterType::Lanczos3)
    };
    Ok(sized.into_raw())
}

/// The largest centred region of a `src_w` × `src_h` picture with the `width` : `height`
/// aspect: (x, y, w, h).
fn centre_crop(src_w: u32, src_h: u32, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let (sw, sh, tw, th) = (
        u64::from(src_w),
        u64::from(src_h),
        u64::from(width),
        u64::from(height),
    );
    // Both results are at most the source side, so they fit in u32.
    let narrow = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
    if sw * th > sh * tw {
        let crop_w = narrow((sh * tw + th / 2) / th).clamp(1, src_w);
        ((src_w - crop_w) / 2, 0, crop_w, src_h)
    } else {
        let crop_h = narrow((sw * th + tw / 2) / tw).clamp(1, src_h);
        (0, (src_h - crop_h) / 2, src_w, crop_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_the_centre_to_the_aspect() {
        assert_eq!(centre_crop(1024, 1024, 768, 512), (0, 170, 1024, 683));
        assert_eq!(centre_crop(512, 768, 512, 768), (0, 0, 512, 768));
        assert_eq!(centre_crop(2000, 1000, 512, 512), (500, 0, 1000, 1000));
    }
}
