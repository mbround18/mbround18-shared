//! The trace route, offline: synthetic pictures and a fake image generator.
#![cfg(all(feature = "trace", feature = "testkit"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::unused_async_trait_impl
)]

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use mbr_imagegen::{
    DynImageGenerator, GenerateRequest, GeneratedImage, GeneratorInfo, ImageGenerator,
};
use mbr_svggen::trace::STYLE_SUFFIX;
use mbr_svggen::{
    CancellationToken, Detail, SvgGenerator, SvgRequest, TraceGenerator, TraceOptions, testkit,
    trace_picture,
};

fn png(width: u32, height: u32, mut pixel: impl FnMut(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_fn(width, height, |x, y| image::Rgb(pixel(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Four flat quadrants and a disc: a picture that traces cleanly.
fn flat(width: u32, height: u32) -> Vec<u8> {
    png(width, height, |x, y| {
        let (cx, cy) = (
            f64::from(x) - f64::from(width) / 2.0,
            f64::from(y) - f64::from(height) / 2.0,
        );
        if cx.hypot(cy) < f64::from(width.min(height)) / 6.0 {
            [240, 200, 80]
        } else {
            match (x < width / 2, y < height / 2) {
                (true, true) => [30, 50, 90],
                (false, true) => [40, 120, 140],
                (true, false) => [230, 110, 80],
                (false, false) => [40, 70, 80],
            }
        }
    })
}

fn fills(svg: &str) -> BTreeSet<String> {
    let doc = roxmltree::Document::parse(svg).unwrap();
    doc.descendants()
        .filter_map(|n| n.attribute("fill"))
        .filter(|f| *f != "none")
        .map(str::to_ascii_lowercase)
        .collect()
}

#[test]
fn a_flat_picture_traces_within_its_palette_and_looks_the_same() {
    let picture = flat(128, 128);
    let image = trace_picture(&picture, &TraceOptions::default().palette(5)).unwrap();
    testkit::assert_vector_only(&image, "flat");
    assert!(
        fills(image.svg.as_str()).len() <= 5,
        "{:?}",
        fills(image.svg.as_str())
    );
    let preview = image.preview_png.as_ref().unwrap();
    let similarity = testkit::ssim(&picture, preview).unwrap();
    assert!(similarity >= 0.9, "ssim {similarity}");
    let record = image.provenance.trace.unwrap();
    assert_eq!(record.detail, Detail::Medium);
    assert!(record.paths > 0);
}

#[test]
fn a_gradient_never_exceeds_the_palette() {
    let picture = png(96, 96, |x, y| {
        [
            u8::try_from(x * 2).unwrap(),
            u8::try_from(y * 2).unwrap(),
            128,
        ]
    });
    for palette in [2, 6, 12] {
        let image = trace_picture(&picture, &TraceOptions::default().palette(palette)).unwrap();
        let n = fills(image.svg.as_str()).len();
        assert!(n <= usize::from(palette), "palette {palette}: {n} colours");
    }
}

#[test]
fn tracing_is_deterministic() {
    let picture = flat(96, 64);
    let a = trace_picture(&picture, &TraceOptions::default()).unwrap();
    let b = trace_picture(&picture, &TraceOptions::default()).unwrap();
    assert_eq!(a.svg, b.svg);
}

#[test]
fn a_noisy_picture_at_high_detail_is_lowered_or_refused() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let picture = png(512, 512, |_, _| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let b = state.to_le_bytes();
        [b[0], b[1], b[2]]
    });
    match trace_picture(
        &picture,
        &TraceOptions::default().palette(64).detail(Detail::High),
    ) {
        Ok(image) => assert_ne!(image.provenance.trace.unwrap().detail, Detail::High),
        Err(e) => assert_eq!(e.code(), "too_complex"),
    }
}

#[test]
fn bad_inputs_are_invalid() {
    assert_eq!(
        trace_picture(b"not a picture", &TraceOptions::default())
            .unwrap_err()
            .code(),
        "invalid_request"
    );
    // Nothing to trace; the tracer itself panics on this one.
    let mut clear = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(8, 8)
        .write_to(&mut clear, image::ImageFormat::Png)
        .unwrap();
    assert_eq!(
        trace_picture(&clear.into_inner(), &TraceOptions::default())
            .unwrap_err()
            .code(),
        "invalid_request"
    );
    let picture = flat(32, 32);
    assert_eq!(
        trace_picture(&picture, &TraceOptions::default().palette(1))
            .unwrap_err()
            .code(),
        "invalid_request"
    );
}

/// Returns a flat picture of the requested size and records each request.
#[derive(Clone, Default)]
struct FlatPictures {
    seen: Arc<Mutex<Vec<GenerateRequest>>>,
}

impl ImageGenerator for FlatPictures {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: "flat-test",
            model_label: "flat pictures".to_owned(),
            workflow_fingerprint: None,
        }
    }
    async fn health(&self) -> mbr_imagegen::Result<()> {
        Ok(())
    }
    async fn generate(
        &self,
        req: GenerateRequest,
        cancel: CancellationToken,
    ) -> mbr_imagegen::Result<GeneratedImage> {
        if cancel.is_cancelled() {
            return Err(mbr_imagegen::GenerateError::Cancelled);
        }
        let bytes = Bytes::from(flat(req.width, req.height));
        let seed = req.seed;
        self.seen.lock().unwrap().push(req);
        Ok(GeneratedImage {
            bytes,
            content_type: "image/png".to_owned(),
            seed_used: seed,
        })
    }
}

#[tokio::test]
async fn the_trace_generator_passes_the_suite() {
    let generator =
        TraceGenerator::builder(DynImageGenerator::new(FlatPictures::default())).finish();
    testkit::run_suite(&generator).await;
}

#[tokio::test]
async fn a_description_goes_to_the_image_model_with_the_style_suffix() {
    let pictures = FlatPictures::default();
    let generator = TraceGenerator::builder(DynImageGenerator::new(pictures.clone())).finish();
    let req = SvgRequest::new("a lighthouse", 160, 96)
        .with_style("poster")
        .with_seed(42);
    let image = generator
        .generate(req, CancellationToken::new())
        .await
        .unwrap();
    let seen = pictures.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0].prompt.starts_with("a lighthouse, poster, "),
        "{}",
        seen[0].prompt
    );
    assert!(seen[0].prompt.ends_with(STYLE_SUFFIX));
    assert_eq!(
        (seen[0].width, seen[0].height, seen[0].seed),
        (160, 96, Some(42))
    );
    assert_eq!(image.provenance.models[0], "flat pictures");
    assert_eq!(image.provenance.seed_used, Some(42));
    assert_eq!(
        testkit::png_size(image.preview_png.as_ref().unwrap()),
        Some((160, 96))
    );
}
