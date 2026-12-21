//! The conformance suite every [`SvgGenerator`] must pass, written against the port, and
//! helpers for testing vector images.
//!
//! Each check is an `async fn` that panics with a message naming the check.
//!
//! ```no_run
//! # #[cfg(feature = "mem")]
//! # async fn demo() {
//! use mbr_svggen::{MemSvgGenerator, testkit};
//!
//! testkit::run_suite(&MemSvgGenerator::new()).await;
//! # }
//! ```

use std::collections::BTreeMap;

use crate::{
    CancellationToken, PolicyMode, SvgError, SvgGenerator, SvgRequest, VectorImage, VectorPolicy,
};

/// A request every generator should be able to make.
#[must_use]
pub fn request() -> SvgRequest {
    SvgRequest::new("a lighthouse at dusk, flat style, three colours", 256, 192)
        .with_style("flat")
        .with_seed(7)
        .with_rounds(1)
        .with_palette(8)
        .with_run_label("testkit")
}

/// Runs every check that a working generator must pass.
///
/// # Panics
/// When a check fails, naming it.
pub async fn run_suite<G: SvgGenerator>(generator: &G) {
    makes_a_vector_only_image(generator).await;
    rejects_invalid_requests(generator).await;
    cancels_before_start(generator).await;
}

/// The image passes the strict vector-only check, its preview (if any) has the requested
/// size, and its provenance names a model.
///
/// # Panics
/// When the check fails.
pub async fn makes_a_vector_only_image<G: SvgGenerator>(generator: &G) {
    let req = request();
    let image = generator
        .generate(req.clone(), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("makes_a_vector_only_image: {e:?}"));
    assert_vector_only(&image, "makes_a_vector_only_image");
    if let Some(png) = &image.preview_png {
        let (w, h) = png_size(png)
            .unwrap_or_else(|| panic!("makes_a_vector_only_image: preview is not a PNG"));
        assert_eq!(
            (w, h),
            (req.width, req.height),
            "makes_a_vector_only_image: preview size"
        );
    }
    assert!(
        !image.provenance.models.is_empty(),
        "makes_a_vector_only_image: provenance names no model"
    );
}

/// Bad fields are refused with `invalid_request`, before any work.
///
/// # Panics
/// When the check fails.
pub async fn rejects_invalid_requests<G: SvgGenerator>(generator: &G) {
    let cases = [
        SvgRequest::new("  ", 256, 256),
        SvgRequest::new("x", 0, 256),
        SvgRequest::new("x", 256, 10_000),
        SvgRequest::new("x", 256, 256).with_rounds(0),
        SvgRequest::new("x", 256, 256).with_palette(1),
    ];
    for req in cases {
        let result = generator
            .generate(req.clone(), CancellationToken::new())
            .await;
        assert!(
            matches!(result, Err(SvgError::Invalid(_))),
            "rejects_invalid_requests: {req:?} gave {result:?}"
        );
    }
}

/// A token cancelled before the call gives `Cancelled`.
///
/// # Panics
/// When the check fails.
pub async fn cancels_before_start<G: SvgGenerator>(generator: &G) {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = generator.generate(request(), cancel).await;
    assert!(
        matches!(result, Err(SvgError::Cancelled)),
        "cancels_before_start: {result:?}"
    );
}

/// Checks that `image`'s document passes the strict vector-only check unchanged.
///
/// # Panics
/// When it doesn't, naming `check`.
pub fn assert_vector_only(image: &VectorImage, check: &str) {
    let checked = VectorPolicy::builder()
        .mode(PolicyMode::Strict)
        .max_bytes(usize::MAX / 4)
        .max_elements(usize::MAX)
        .max_depth(usize::MAX)
        .check(image.svg.as_str())
        .unwrap_or_else(|e| panic!("{check}: the document is not vector-only: {e:?}"));
    assert!(checked.removed.is_empty(), "{check}: {:?}", checked.removed);
}

/// The width and height of a PNG, from its header.
#[must_use]
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

/// The structural similarity of two pictures of the same size, compared in grayscale over
/// 8 × 8 windows (1.0 is identical). Returns `None` when either isn't a decodable picture or
/// their sizes differ.
#[must_use]
pub fn ssim(a: &[u8], b: &[u8]) -> Option<f64> {
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    let first = image::load_from_memory(a).ok()?.to_luma8();
    let second = image::load_from_memory(b).ok()?.to_luma8();
    if first.dimensions() != second.dimensions() {
        return None;
    }
    let width = first.width() as usize;
    let height = first.height() as usize;
    let mut total = 0.0;
    let mut windows = 0u32;
    for y0 in (0..height.saturating_sub(7)).step_by(4) {
        for x0 in (0..width.saturating_sub(7)).step_by(4) {
            let mut sums = Sums::default();
            for y in y0..y0 + 8 {
                for x in x0..x0 + 8 {
                    sums.add(
                        f64::from(first.as_raw()[y * width + x]),
                        f64::from(second.as_raw()[y * width + x]),
                    );
                }
            }
            total += sums.ssim(C1, C2);
            windows += 1;
        }
    }
    (windows > 0).then(|| total / f64::from(windows))
}

/// Running sums over one window.
#[derive(Default)]
struct Sums {
    first: f64,
    second: f64,
    first_sq: f64,
    second_sq: f64,
    product: f64,
    n: f64,
}

impl Sums {
    fn add(&mut self, p: f64, q: f64) {
        self.first += p;
        self.second += q;
        self.first_sq = p.mul_add(p, self.first_sq);
        self.second_sq = q.mul_add(q, self.second_sq);
        self.product = p.mul_add(q, self.product);
        self.n += 1.0;
    }

    fn ssim(&self, c1: f64, c2: f64) -> f64 {
        let mean_p = self.first / self.n;
        let mean_q = self.second / self.n;
        let var_p = mean_p.mul_add(-mean_p, self.first_sq / self.n);
        let var_q = mean_q.mul_add(-mean_q, self.second_sq / self.n);
        let cov = mean_p.mul_add(-mean_q, self.product / self.n);
        let numerator = (2.0 * mean_p).mul_add(mean_q, c1) * 2.0f64.mul_add(cov, c2);
        let denominator = mean_p.mul_add(mean_p, mean_q.mul_add(mean_q, c1)) * (var_p + var_q + c2);
        numerator / denominator
    }
}

/// The serialised content of every `<g id="…">` in `svg`, keyed by id, for checking that a
/// revision left the groups it didn't name alone.
#[must_use]
pub fn groups(svg: &str) -> BTreeMap<String, String> {
    let Ok(doc) = roxmltree::Document::parse(svg) else {
        return BTreeMap::new();
    };
    doc.descendants()
        .filter(|n| n.has_tag_name("g"))
        .filter_map(|n| {
            let id = n.attribute("id")?;
            Some((id.to_owned(), svg[n.range()].to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(pixels: &[u8], w: u32, h: u32) -> Vec<u8> {
        let img = image::GrayImage::from_raw(w, h, pixels.to_vec()).expect("buffer");
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png)
            .expect("encode");
        out.into_inner()
    }

    #[test]
    fn ssim_of_identical_and_inverted() {
        let pixels: Vec<u8> = (0..32 * 32)
            .map(|i| u8::try_from((i * 7) % 256).unwrap_or(0))
            .collect();
        let inverted: Vec<u8> = pixels.iter().map(|p| 255 - p).collect();
        let a = png(&pixels, 32, 32);
        let b = png(&inverted, 32, 32);
        assert!((ssim(&a, &a).expect("same") - 1.0).abs() < 1e-9);
        assert!(ssim(&a, &b).expect("inverted") < 0.1);
        assert!(ssim(&a, &png(&pixels[..16 * 16], 16, 16)).is_none());
    }

    #[test]
    fn groups_by_id() {
        let g = groups(
            r#"<svg xmlns="http://www.w3.org/2000/svg"><g id="a"><rect/></g><g><g id="b"/></g></svg>"#,
        );
        assert_eq!(g.len(), 2);
        assert_eq!(g["a"], "<g id=\"a\"><rect/></g>");
    }
}
