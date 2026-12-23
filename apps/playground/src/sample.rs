//! A stand-in picture for builds without the `gpu` feature: hills under a moon, tinted by the
//! seed, so every later step has something to work on.

use mbr_imagegen::{
    CancellationToken, GenerateError, GenerateRequest, GeneratedImage, GeneratorInfo,
    ImageGenerator, Result,
};
use mbr_svggen::{VectorPolicy, render_png};

#[derive(Debug, Clone, Copy)]
pub(crate) struct SamplePainter;

fn scene(seed: u64) -> String {
    const SKIES: [[&str; 4]; 4] = [
        ["#2b3a67", "#f4d58d", "#4f6d7a", "#1f2f46"],
        ["#5b2a4e", "#ffd6a5", "#a44a5c", "#3a1c33"],
        ["#1d4d4f", "#f7f0c6", "#3b8070", "#12302f"],
        ["#6a4c93", "#ffe8a3", "#8a6fb0", "#38265a"],
    ];
    let [sky, moon, far, near] = SKIES[usize::from(seed.to_le_bytes()[0]) % SKIES.len()];
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" preserveAspectRatio="xMidYMid slice"><path fill="{sky}" d="M-100-100H200V200H-100Z"/><circle cx="68" cy="28" r="11" fill="{moon}"/><path fill="{far}" d="M-100 70L10 48L32 66L55 42L82 68L200 50V200H-100Z"/><path fill="{near}" d="M-100 90L20 74L60 88L200 72V200H-100Z"/><path fill="{moon}" d="M28 78V66L34 60L40 66V78Z"/></svg>"#
    )
}

impl ImageGenerator for SamplePainter {
    fn describe(&self) -> GeneratorInfo {
        GeneratorInfo {
            adapter: "sample",
            model_label: "sample picture".to_owned(),
            workflow_fingerprint: None,
        }
    }

    fn health(&self) -> impl Future<Output = Result<()>> + Send {
        std::future::ready(Ok(()))
    }

    fn generate(
        &self,
        req: GenerateRequest,
        _cancel: CancellationToken,
    ) -> impl Future<Output = Result<GeneratedImage>> + Send {
        let seed = req.seed.unwrap_or(0);
        let png = VectorPolicy::default()
            .check(&scene(seed))
            .and_then(|checked| render_png(&checked.svg, req.width, req.height));
        std::future::ready(match png {
            Ok(bytes) => Ok(GeneratedImage {
                bytes,
                content_type: "image/png".to_owned(),
                seed_used: Some(seed),
            }),
            Err(e) => Err(GenerateError::BadOutput(e.to_string())),
        })
    }
}
