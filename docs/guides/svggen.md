# Making vector pictures with mbr-svggen

`mbr-svggen` makes pictures as real SVG documents: shapes, paths, gradients and text that scale to any size and open in any vector editor. It never hands back a raster picture wrapped in an SVG. Crate reference: [`crates/mbr-svggen/llms.md`](../../crates/mbr-svggen/llms.md).

## 1. Pick a route

| | Author route | Trace route |
|---|---|---|
| How | A language model writes the SVG, looks at the render and improves it | An image model paints a flat picture; it is traced into colour shapes |
| Good for | Icons, logos, badges, diagrams, posters, anything you will edit | Illustrations with many shapes, a picture you already have |
| Output | Named layers (`<g id="sky">`), small files | Stacked colour layers, larger files |
| Changes later | `revise("make the sky warmer")` | Make it again |
| Needs | A vision language model | An `mbr-imagegen` generator, or just the picture |

Both routes give the same `VectorImage`: the document, a PNG preview and a record of how it was made.

## 2. The author route on your own GPU

The author route talks to a model through the `LanguageModel` port. `author-chat` connects to any local server that speaks the chat-completions protocol, so you can change the server or the model without changing code. The model must accept images, because it critiques its own renders.

1. Run a vision model on a local server, for example llama.cpp's `llama-server` with a vision model and its projector file, or Ollama.
2. Point the generator at it:

```rust,ignore
let model = ChatCompletions::builder("http://localhost:8080/v1", "qwen2.5-vl").finish()?;
let generator = AuthorGenerator::builder(Arc::new(model)).finish();
let image = generator
    .generate(SvgRequest::new("a fox logo", 512, 512).with_style("geometric"), cancel)
    .await?;
```

- `with_rounds(n)` sets how many write-render-critique rounds run (default 3). The best-scored round is returned, not the last.
- `.critic(other_model)` uses a second model for the critiques.
- A server that wants a key gets `.api_key(SecretString)`. Keep keys in `.env`, never in the repository.

### Changing a picture

```rust,ignore
let warmer = generator
    .revise(SvgRevision::new(image.svg, "make the sky warmer", 512, 512), cancel)
    .await?;
```

The model is asked to change only the layers the instruction names. `testkit::groups` lets you check which layers changed.

## 3. The trace route

```rust,ignore
// From a description, through any mbr-imagegen generator:
let generator = TraceGenerator::builder(images).finish();
let image = generator.generate(SvgRequest::new("a mountain lake", 1024, 768).with_palette(12), cancel).await?;

// From a picture you already have:
let image = trace_picture(&png, &TraceOptions::default().palette(12).detail(Detail::Medium))?;
```

- `palette` caps the number of colours (2–64, default 16).
- `detail` trades fidelity for size: low (up to 300 KB), medium (1 MB, the default), high (3 MB). A trace over its limits is retried once a level lower.
- The description is sent with a flat-style suffix ("flat vector illustration, solid colours…") so the picture traces cleanly.

## 4. What the vector-only check does

Every document, from either route or from `VectorPolicy::check` on its own, is parsed and rebuilt from an allow-list.

- **Removed (repair mode) or refused (strict mode):** `<image>`, `foreignObject`, scripts, event handlers, animation, links to anything outside the document, `@import` and `@font-face`, and `data:` URLs.
- **Always refused:** documents with a DTD.
- **Errors:** documents over the size, element, depth or path limits fail with `too_complex`.

What repair removed is listed in `provenance.removed`. Use `PolicyMode::Strict` when you'd rather fail than get a repaired document.

## 5. Errors

| Code | Meaning | What to do |
|---|---|---|
| `invalid_request` | A field is out of range | Fix the request |
| `generator_unreachable` | The model server or image generator didn't answer | Check it is running |
| `timeout` | An answer took too long | Raise the timeout or use a smaller model |
| `cancelled` | You cancelled | — |
| `bad_output` | An unusable answer | Retry |
| `no_valid_round` | No round produced a usable document | Retry, or use a stronger model |
| `policy_violation` | Strict mode met refused content, or a DTD | Use repair mode |
| `too_complex` | Over the size limits | Lower `detail` or `palette` |
| `unsupported` | The route can't revise | Use the author route |
| `out_of_memory` | The image generator ran out of GPU memory | Free the GPU and retry |

## 6. Testing your code

`MemSvgGenerator` (feature `mem`) returns a fixed layered document without any model. To test against the author loop without a model, implement `LanguageModel` with queued answers. Run `testkit::run_suite` against any generator you write.
