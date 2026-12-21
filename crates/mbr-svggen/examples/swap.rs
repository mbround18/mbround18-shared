//! The application code takes a `DynSvgGenerator` and never names a route, so swapping the
//! in-memory generator for the author or trace route is a change to one line of wiring.
//!
//! Run it with `cargo run -p mbr-svggen --example swap --features mem,render`.

use mbr_svggen::{CancellationToken, DynSvgGenerator, MemSvgGenerator, SvgGenerator, SvgRequest};

/// Application code: makes one picture and writes it next to its preview.
async fn poster(
    generator: &DynSvgGenerator,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let request = SvgRequest::new("a lighthouse at dusk", 800, 600).with_style("flat poster");
    let image = generator
        .generate(request, CancellationToken::new())
        .await?;
    std::fs::write(out.join("poster.svg"), image.svg.as_str())?;
    if let Some(png) = &image.preview_png {
        std::fs::write(out.join("poster.png"), png)?;
    }
    println!(
        "{} bytes from {:?}, {} removed by the check",
        image.svg.len(),
        image.provenance.route,
        image.provenance.removed.len()
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The one line to change: AuthorGenerator or TraceGenerator go here instead.
    let generator = DynSvgGenerator::new(MemSvgGenerator::new());
    poster(&generator, &std::env::temp_dir()).await
}
