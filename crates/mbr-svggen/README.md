# mbr-svggen

Pictures as real vector documents: paths, shapes, gradients and text you can scale and edit, never a raster wrapped in SVG. Two routes behind one port, a checker that guarantees the output is vector-only, a renderer for previews and an in-memory generator for tests.

```toml
[dependencies]
mbr-svggen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["author-chat", "trace"] }

[dev-dependencies]
mbr-svggen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.4.0", features = ["mem", "testkit"] }
```

Guide: [`docs/guides/svggen.md`](../../docs/guides/svggen.md).

## Purpose

`SvgGenerator` is the port: `describe()`, `health()`, `generate(request, cancel)` and `revise(revision, cancel)`. `DynSvgGenerator` is the cloneable handle for app state and an `mbr-health` check.

- **Author route.** A language model writes the SVG, it is rendered, a vision model critiques the render, and the model revises it; the best round wins. The model is anything behind the `LanguageModel` port. `author-chat` talks to a local model server (llama.cpp, Ollama, vLLM) over the chat-completions protocol, so no vendor is built in.
- **Trace route.** A picture, made by any `mbr-imagegen` generator in a flat style or given, is traced into layered colour paths.

Every document passes `VectorPolicy::check`, which rebuilds it from an allow-list: embedded rasters, `foreignObject`, scripts, event handlers, animation and external references never get through.

## When not to use

- Photographs or photo-real pictures: use `mbr-imagegen`. Tracing a photo gives a large, flat-looking file.
- Untrusted SVG you didn't generate: `VectorPolicy::check` handles it, but you don't need the generators for that.
- Animation: the checker removes it.

## Features

| Feature | Adds |
|---|---|
| `render` | `render_png` and `outline_text` with `resvg` |
| `mem` | `MemSvgGenerator`: a fixed layered document, for tests |
| `testkit` | the conformance suite, `ssim`, `groups` |
| `author` | `AuthorGenerator` and the `LanguageModel` port |
| `author-chat` | `ChatCompletions`: a model on a chat-completions server |
| `trace` | `TraceGenerator` and `trace_picture` |

None is on by default. The port, the types and `VectorPolicy` need no feature.

## Wiring example

```rust,no_run
use std::sync::Arc;

use mbr_svggen::author::ChatCompletions;
use mbr_svggen::{AuthorGenerator, CancellationToken, DynSvgGenerator, SvgGenerator, SvgRequest};

async fn poster() -> Result<String, Box<dyn std::error::Error>> {
    // A vision model served on this machine, for example by llama.cpp's llama-server.
    let model = ChatCompletions::builder("http://localhost:8080/v1", "qwen2.5-vl").finish()?;
    let generator = DynSvgGenerator::new(AuthorGenerator::builder(Arc::new(model)).finish());
    let request = SvgRequest::new("a lighthouse at dusk", 1024, 768).with_style("flat poster");
    let image = generator.generate(request, CancellationToken::new()).await?; // Err(e) => e.code()
    Ok(image.svg.into_string())
}
```
