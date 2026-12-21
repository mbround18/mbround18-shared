//! Live runs against real models and pictures. Ignored by default; see
//! `specs/028-svggen/quickstart.md`.
//!
//! - `author_ten_prompts`: `SVGGEN_BASE_URL` (a chat-completions server, such as
//!   `http://localhost:8080/v1`), `SVGGEN_MODEL`, optionally `SVGGEN_API_KEY` and
//!   `SVGGEN_MAX_SECS` (default 60 per prompt). Results go to `SVGGEN_OUT`.
//! - `trace_spike_stills` and `trace_ten_prompts`: pictures from `SVGGEN_STILLS` or
//!   `SVGGEN_PICTURES` (PNG files), results to `SVGGEN_OUT`.
#![cfg(all(feature = "testkit", feature = "author-chat", feature = "trace"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mbr_svggen::author::ChatCompletions;
use mbr_svggen::{
    AuthorGenerator, CancellationToken, Detail, SvgGenerator, SvgRequest, SvgRevision,
    TraceOptions, VectorImage, testkit, trace_picture,
};
use secrecy::SecretString;

const PROMPTS: [(&str, &str, &str); 10] = [
    (
        "poster",
        "a lighthouse on a cliff at dusk, two birds in the sky",
        "flat poster",
    ),
    ("icon", "a paper plane", "app icon"),
    ("logo", "a fox head made of simple geometric shapes", "logo"),
    (
        "landscape",
        "rolling hills under a big sun",
        "minimal landscape",
    ),
    ("character", "a friendly robot waving", "cartoon"),
    (
        "diagram",
        "the water cycle: sea, cloud, rain, river",
        "infographic",
    ),
    (
        "isometric",
        "a small isometric room with a desk and a plant",
        "isometric",
    ),
    ("pattern", "a seamless pattern of leaves", "pattern"),
    ("badge", "a round badge that says SVG", "badge"),
    (
        "illustration",
        "a tiefling drinking tea in a cosy tavern",
        "storybook illustration",
    ),
];

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn out() -> PathBuf {
    let dir = PathBuf::from(env("SVGGEN_OUT"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn save(dir: &std::path::Path, name: &str, image: &VectorImage) {
    std::fs::write(dir.join(format!("{name}.svg")), image.svg.as_str()).unwrap();
    if let Some(png) = &image.preview_png {
        std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
    }
}

fn pngs(dir: &str) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(env(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(p).unwrap())
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs a model server: SVGGEN_BASE_URL, SVGGEN_MODEL, SVGGEN_OUT"]
async fn author_ten_prompts() {
    let mut model = ChatCompletions::builder(env("SVGGEN_BASE_URL"), env("SVGGEN_MODEL"));
    if let Ok(key) = std::env::var("SVGGEN_API_KEY") {
        model = model.api_key(SecretString::from(key));
    }
    let generator = AuthorGenerator::builder(Arc::new(model.finish().unwrap())).finish();
    generator.health().await.unwrap();
    let limit =
        Duration::from_secs(std::env::var("SVGGEN_MAX_SECS").map_or(60, |s| s.parse().unwrap()));
    let dir = out();
    let mut poster = None;
    for (name, prompt, style) in PROMPTS {
        let started = Instant::now();
        let request = SvgRequest::new(prompt, 1024, 768)
            .with_style(style)
            .with_rounds(3);
        let image = generator
            .generate(request, CancellationToken::new())
            .await
            .unwrap();
        let took = started.elapsed();
        save(&dir, name, &image);
        println!(
            "{name}: {} bytes, {took:.1?}, scores {:?}, best {:?}",
            image.svg.len(),
            image
                .provenance
                .rounds
                .iter()
                .map(|r| r.score)
                .collect::<Vec<_>>(),
            image.provenance.best_round
        );
        testkit::assert_vector_only(&image, name);
        assert!(
            image.svg.len() < 200_000,
            "{name}: {} bytes",
            image.svg.len()
        );
        assert!(took < limit, "{name}: {took:?}");
        if name == "poster" {
            poster = Some(image);
        }
    }
    // US3: three revisions of the poster, each keeping the layers it doesn't name.
    let mut current = poster.unwrap();
    for (i, change) in [
        "make the sky warmer",
        "remove the second bird",
        "thicker outlines",
    ]
    .into_iter()
    .enumerate()
    {
        let rev = SvgRevision::new(current.svg.clone(), change, 1024, 768);
        let next = generator
            .revise(rev, CancellationToken::new())
            .await
            .unwrap();
        let (before, after) = (
            testkit::groups(current.svg.as_str()),
            testkit::groups(next.svg.as_str()),
        );
        let changed: Vec<_> = before
            .keys()
            .chain(after.keys())
            .filter(|id| before.get(*id) != after.get(*id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        println!("revision {}: {change}: changed layers {changed:?}", i + 1);
        testkit::assert_vector_only(&next, change);
        save(&dir, &format!("poster-rev{}", i + 1), &next);
        current = next;
    }
}

#[test]
#[ignore = "needs stills: SVGGEN_STILLS, SVGGEN_OUT"]
fn trace_spike_stills() {
    let dir = out();
    for (name, picture) in pngs("SVGGEN_STILLS") {
        for detail in [Detail::Low, Detail::Medium] {
            let started = Instant::now();
            let image = trace_picture(&picture, &TraceOptions::default().detail(detail)).unwrap();
            let took = started.elapsed();
            let ssim = testkit::ssim(&picture, image.preview_png.as_ref().unwrap()).unwrap();
            println!(
                "{name} {detail:?}: {} bytes, {took:.1?}, ssim {ssim:.3}",
                image.svg.len()
            );
            save(&dir, &format!("{name}-{}", detail.as_str()), &image);
            testkit::assert_vector_only(&image, &name);
            assert!(took < Duration::from_secs(5), "{name}: {took:?}");
            assert!(image.svg.len() < 1_000_000, "{name}");
            if detail == Detail::Medium {
                assert!(ssim >= 0.8, "{name}: ssim {ssim}");
            }
        }
    }
}

#[test]
#[ignore = "needs Z-Image pictures of the ten prompts: SVGGEN_PICTURES, SVGGEN_OUT"]
fn trace_ten_prompts() {
    let dir = out();
    for (name, picture) in pngs("SVGGEN_PICTURES") {
        let image = trace_picture(&picture, &TraceOptions::default()).unwrap();
        let ssim = testkit::ssim(&picture, image.preview_png.as_ref().unwrap()).unwrap();
        println!("{name}: {} bytes, ssim {ssim:.3}", image.svg.len());
        save(&dir, &format!("{name}-trace"), &image);
        testkit::assert_vector_only(&image, &name);
    }
}
