## Purpose
Vector-image generation port. `SvgGenerator` has `describe()` (adapter and models), `health()`, `generate(SvgRequest, CancellationToken) -> VectorImage` and `revise(SvgRevision, CancellationToken) -> VectorImage` (default `Unsupported`). `DynSvgGenerator` is the cloneable handle and an `mbr_health::HealthCheck` named `svggen`; it is `Down` with the error code.

- `SvgRequest::new(prompt, width, height)` with `with_style` (up to 8 hints of up to 100 characters), `with_seed`, `with_rounds` (1–8, default 3), `with_palette` (2–64, default 16), `with_detail(Detail::Low | Medium | High)`, `with_policy(PolicyMode::Repair | Strict)`, `with_outline_text(bool)`, `with_run_label`. The prompt is 1–4000 characters; sides are 16–4096. `validate()` names the first bad field.
- `SvgRevision::new(svg, instruction, width, height)` with `rounds` (default 1) and `policy`; the instruction is 1–2000 characters.
- `VectorImage { svg: SvgDocument, preview_png: Option<Bytes>, provenance }`. `SvgDocument` can only be built by the checker. `Provenance` has `route`, `models`, `rounds` (`RoundRecord { round, score, usable, bytes }`), `best_round`, `seed_used`, `removed` (`Removed { kind, name, count }`) and `trace` (`TraceRecord { palette, detail, paths }`).
- `VectorPolicy::builder().mode(..).max_bytes(..).max_elements(..).max_depth(..).max_paths(..)`, `.check(svg) -> Checked { svg, removed, elements, paths }`. Defaults: repair, 1 MB, 20,000 elements, depth 32. It parses with DTDs refused, rebuilds from an allow-list, unwraps `<a>` and `<switch>`, turns `xlink:href` into `href`, allows only local `#id` references and `url(#id)`, keeps only presentation CSS (no at-rules), and adds a `viewBox` when missing. Repair removes and records; strict refuses.

`SvgError::code()` is one of `invalid_request`, `generator_unreachable`, `timeout`, `cancelled`, `out_of_memory`, `bad_output`, `policy_violation`, `too_complex`, `no_valid_round` or `unsupported`. Errors never carry the prompt.

Spans: `svggen.generate` and `svggen.revise` (`svggen.adapter`, `svggen.bytes`, `svggen.removed`, `svggen.best_round`, `outcome`), `svggen.round` (`svggen.round`, `svggen.score`, `svggen.usable`) and `svggen.trace` (`svggen.palette`, `svggen.detail`, `svggen.paths`). Prompts and documents are never recorded. The crate initialises no subscriber.

## When not to use
- Do not use it for photographs or photo-real pictures; use `mbr-imagegen`.
- Do not expect animation; the checker removes it.
- Do not use it to queue jobs; one call makes one picture and the consumer queues.

## Features
- `render`: `render_png(doc, width, height)` (sides 1–16384, the view box scaled to fit) and `outline_text(doc, &policy)` (text to paths, with the system fonts).
- `mem`: `MemSvgGenerator::new()`: a fixed document with groups `sky-layer`, `sun` and `ground`, scaled to the request, with a preview when `render` is on; `set_unreachable(bool)`; supports `revise`.
- `testkit`: `run_suite(&generator)`, `makes_a_vector_only_image`, `rejects_invalid_requests`, `cancels_before_start`, `assert_vector_only`, `png_size`, `ssim(a, b)` and `groups(svg)` (each `<g id>` to its source).
- `author`: `AuthorGenerator::builder(Arc<dyn LanguageModel>).critic(..).rounds(..).finish()`. Each round: the author writes the document in a fenced block; it is checked and rendered; the critic (the author unless set; it must accept images) returns `{"score": 1–10, "issues": [..]}`; the next round gets the document, the render and the issues. The best-scored round is returned (ties go to the later one). An unusable answer is retried once with the error; a critique that isn't JSON scores 0. No usable round is `NoValidRound`. `revise` sends the document and the instruction and asks to keep the other layers. `LanguageModel` has `label()`, `health()` (default up) and `complete(Vec<Message>, CancellationToken) -> String`; `Message` holds `Role` and `Part::Text` or `Part::Png`.
- `author-chat`: `author::ChatCompletions::builder(base_url, model).api_key(SecretString).timeout(..).max_tokens(..).finish()`. `base_url` is the one `/chat/completions` hangs off (`http://localhost:8080/v1` for llama-server, `http://localhost:11434/v1` for Ollama). Images go as `image_url` data URLs. The key is optional and sent as a bearer token. Defaults: 10-minute timeout, 16,000 tokens. Transport errors and 401/403/404/408/429/5xx are `generator_unreachable` (`timeout` on a timeout); other statuses, empty or cut-off answers are `bad_output`. `health()` reads `/models`.
- `trace`: `TraceGenerator::builder(DynImageGenerator).finish()` asks the image generator for the description plus a flat-style suffix, then traces. `trace_picture(png, &TraceOptions::default().palette(16).detail(Detail::Medium).policy(..).preview(w, h))` traces a picture you have. `vtracer` caps the colours at the palette. Limits per detail: low 300 KB and 500 paths, medium 1 MB and 2,000, high 3 MB and 8,000; over them it retries once a level lower, then fails `too_complex`. `revise` is `Unsupported`.

## Environment
None at run time; the consumer gives the server address and model name. The ignored live tests read `SVGGEN_BASE_URL`, `SVGGEN_MODEL`, `SVGGEN_API_KEY`, `SVGGEN_MAX_SECS`, `SVGGEN_STILLS`, `SVGGEN_PICTURES` and `SVGGEN_OUT`.

## Wiring example
```rust,no_run
use mbr_svggen::{trace_picture, Detail, TraceOptions};

fn trace(png: &[u8]) -> Result<String, mbr_svggen::SvgError> {
    let image = trace_picture(png, &TraceOptions::default().palette(12).detail(Detail::Medium))?;
    Ok(image.svg.into_string())
}
```

## Test adapter
`MemSvgGenerator` (feature `mem`) needs no model, GPU or network; `set_unreachable(true)` tests the health path. For your own adapter or model, run `testkit::run_suite(&generator)` (feature `testkit`). To test the author loop without a model, implement `LanguageModel` with queued answers.
