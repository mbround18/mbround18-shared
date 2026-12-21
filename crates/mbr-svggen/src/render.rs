//! Rendering checked documents with `resvg`.

use std::sync::{Arc, LazyLock};

use bytes::Bytes;

use crate::error::{Result, SvgError};
use crate::policy::VectorPolicy;
use crate::types::SvgDocument;

/// The system fonts, loaded once when text first needs one.
static FONTS: LazyLock<Arc<usvg::FontdbResolver>> =
    LazyLock::new(|| Arc::new(usvg::FontdbResolver::system()));

fn parse(doc: &SvgDocument) -> Result<usvg::Tree> {
    let options = usvg::Options::default();
    let resolvers = usvg::Resolvers {
        font: FONTS.as_ref(),
        // Checked documents hold no images; refuse any anyway.
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    usvg::Tree::from_str(doc.as_str(), &options, &resolvers)
        .map_err(|e| SvgError::BadOutput(format!("could not render: {e}")))
}

/// Renders `doc` to a PNG of `width` × `height` pixels, scaling its view box to fit.
///
/// # Errors
/// [`SvgError::Invalid`] for a zero or oversized side; [`SvgError::BadOutput`] when the
/// document can't be rendered.
pub fn render_png(doc: &SvgDocument, width: u32, height: u32) -> Result<Bytes> {
    if width == 0 || width > 16_384 {
        return Err(SvgError::Invalid("width"));
    }
    if height == 0 || height > 16_384 {
        return Err(SvgError::Invalid("height"));
    }
    let tree = parse(doc)?;
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(width, height).ok_or(SvgError::Invalid("size"))?;
    let size = tree.size();
    #[allow(clippy::cast_precision_loss)]
    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map(Bytes::from)
        .map_err(|e| SvgError::BadOutput(format!("could not encode PNG: {e}")))
}

/// `doc` with its text converted to paths, so it needs no fonts. The result is checked again
/// under `policy`.
///
/// # Errors
/// [`SvgError::BadOutput`] when the document can't be parsed; any error of
/// [`VectorPolicy::check`].
pub fn outline_text(doc: &SvgDocument, policy: &VectorPolicy) -> Result<SvgDocument> {
    let tree = parse(doc)?;
    let options = usvg::WriteOptions {
        preserve_text: false,
        ..usvg::WriteOptions::default()
    };
    Ok(policy.check(&tree.to_string(&options))?.svg)
}
