# Research: svggen

Decisions R1–R10 for [plan.md](plan.md). Crate versions and licences were checked with `cargo info` on 2026-12-21.

## R1. A new crate, `mbr-svggen`

- **Decision:** A new library crate. It depends on `mbr-imagegen` only through its port (the `trace` feature uses `DynImageGenerator`), as `mbr-videogen`'s `compose` does.
- **Rationale:** The output is a document, not pixels. The image port's `GeneratedImage` is bytes plus a content type, and has no room for the SVG's provenance (route, rounds, scores, what the checker removed). Putting it in `mbr-imagegen` would also pull an SVG parser and renderer into every image user.
- **Alternatives:** a route inside `mbr-imagegen` that returns `image/svg+xml` bytes (loses provenance and revision); a feature of `mbr-videogen`'s `compose` (unrelated).

## R2. The vector-only check is an allow-list, run on the raw document

- **Decision:** `VectorPolicy::check` parses the raw SVG with `roxmltree` (0.21, MIT/Apache-2.0, no `unsafe`) and rebuilds it with `quick-xml` (0.43, already in the workspace). Only allow-listed elements and attributes are kept:
  - elements: shapes, `path`, `g`, `defs`, `use`, `symbol`, `clipPath`, `mask`, `linearGradient`, `radialGradient`, `stop`, `pattern`, `filter` with a fixed list of `fe*` primitives, `text`, `tspan`, `title`, `desc`;
  - attributes: presentation and geometry attributes, `id`, `class`, `transform`, `viewBox`; `href` and `xlink:href` only as a local `#id`; `url(...)` only as `url(#id)`;
  - `<style>` elements and `style` attributes are reduced to the same presentation properties, with any `url()` other than `url(#id)`, `@import` and `@font-face` removed.
  Everything else is dropped and recorded in `Removed`. In `Strict` mode, anything dropped is an error instead.
- **Rationale:** A deny-list misses new tricks (`<animate>` setting `href`, `<set>`, entity expansion, CSS `url()`). Checking the raw document matters: `usvg` resolves and normalises, so it would hide what the input contained. `roxmltree` refuses DTDs and entity declarations by default, which closes entity expansion.
- **Alternatives:** check after `usvg` (hides the input); `ammonia`-style HTML sanitisers (not SVG-aware); regexes (unsound).

## R3. Rendering with `resvg`

- **Decision:** `resvg`/`usvg` 0.51 (MIT/Apache-2.0) behind the `render` feature, rendering to PNG with `tiny-skia`. Text uses `fontdb` with the system fonts, plus the generic families mapped to fonts found there. `outline_text` converts text to paths through `usvg` for self-contained files.
- **Rationale:** Pure Rust, the most complete SVG renderer outside browsers, and deterministic for a given font set.
- **Alternatives:** a headless browser (heavy, not deterministic); `librsvg` (C, GObject).
- **Browser agreement (FR-003)** is checked by a Playwright test outside the unit suite (quickstart step 5): the fixed set rendered in Chromium and with `resvg`, compared by SSIM.

## R4. Tracing with `vtracer`, after colour quantisation

- **Decision:** `vtracer` 1.0 (MIT/Apache-2.0, from visioncortex), in stacked mode with spline paths. Before tracing, the picture is reduced to the requested palette with a seeded k-means in Lab colour space (our code, about 150 lines). That makes "at most N colours" exact, which `vtracer`'s `color_precision` alone doesn't guarantee.
  - Detail levels (`Low`, `Medium`, `High`) map to `filter_speckle`, `corner_threshold`, `length_threshold`, `splice_threshold` and `path_precision` presets.
  - If a trace exceeds the level's path cap, it is retried once at the next lower level, then fails with `TooComplex`.
- **Rationale:** Pure Rust, fast (well under a second at 1024 px), and its stacked output layers well in editors.
- **Update (implementation, 2026-12-21):** `vtracer` 1.0 is a pipeline framework with its own `max_colors` ("auto-quantize to at most this many colours"), so the crate uses it instead of its own k-means. The palette tests check the cap. Its `CancelToken` is wired to the request's cancellation.
- **Alternatives:** `potrace` (GPL, one colour); a spline fitter of our own (large).

## R5. The authoring loop

- **Decision:**
  1. The author model gets a system prompt with the rules: the view box, the palette, named groups (`<g id="sky">` and so on), no raster or external content, and a size budget. It returns the SVG in one fenced block.
  2. The SVG is checked (R2), in `Repair` mode, and rendered (R3).
  3. The critic gets the description and the render, and returns JSON: a score from 1 to 10 and a list of concrete issues.
  4. The author revises, given the description, its last SVG, the render and the critique.
  - Default: 3 rounds. The round with the best score is returned, not the last.
  - A round whose SVG can't be parsed is retried once, with the parse error in the prompt; a second failure counts as a failed round.
- **Rationale:** A rendered image in the loop is what makes the result look finished: models write plausible SVG blind, but misplace shapes. Named groups make revisions (US3) and their preservation checkable.
- **Revision (US3):** one author call with the existing SVG and the request. The test checks that groups the request didn't name are unchanged.

## R6. The model port

- **Decision:** A small port in `mbr-svggen` behind the `author` feature: `LanguageModel::complete(messages) -> String`, where a message holds text and PNG images. The author and critic can be the same model or two.
  - Adapters: `author-chat` for the OpenAI-compatible chat API (it also covers local servers: llama.cpp, vLLM, Ollama) on `reqwest` with `rustls`. API keys are `SecretString`.
  - Neither adapter has a default model: the caller names it. The guide recommends models from the rating round (SC-002), with model ids checked against the provider's docs at implementation time.
- **Rationale:** The spec says no provider is hard-wired (FR-004). A port this small doesn't warrant its own crate yet.
- **Update (2026-12-21):** the owner dropped `author-anthropic`: authoring runs on a local model on the GPU, served over the OpenAI-compatible API (llama.cpp, Ollama or vLLM), so `author-chat` is the only adapter and its API key is optional. The owner wants no vendor lock-in: the core knows only the `LanguageModel` port, and the adapter speaks the generic chat-completions protocol any of those servers serve, so changing server or model is a URL and a name.
- **Follow-up:** if a second crate needs a model port, it moves into its own crate (`mbr-llm`) with these adapters.
- **Alternatives:** a vendor SDK (violates principle I in the core); only one adapter (excludes either local or cloud use).

## R7. Text-to-trace uses the image port

- **Decision:** `TraceGenerator` takes any `DynImageGenerator`. For a description, it appends a style suffix ("flat vector illustration, solid colours, clean shapes, no gradients, no texture, no text") and asks for the requested size. The image generator handles its own GPU lock.
- **Rationale:** Same pattern as `Scene` in `mbr-videogen`, with no model dependency in `mbr-svggen`.

## R8. Limits

- **Decision:** Defaults per route and level, all overridable in the policy:

| | Bytes | Elements | Depth | Path count |
|---|---|---|---|---|
| Author | 200 KB | 2,000 | 12 | — |
| Trace, Low | 300 KB | — | 4 | 500 |
| Trace, Medium | 1 MB | — | 4 | 2,000 |
| Trace, High | 3 MB | — | 4 | 8,000 |

- **Rationale:** SC-006's sizes, and room for an editor to stay responsive.

## R9. Errors

- **Decision:** `SvgError`, `#[non_exhaustive]`, with the image port's codes (`invalid_request`, `generator_unreachable`, `cancelled`, `timeout`, `bad_output` …) and three of its own: `policy_violation` (strict mode), `too_complex` (over a limit) and `no_valid_round` (every author round failed).

## R10. Similarity measure for tests

- **Decision:** A small grayscale SSIM (8 × 8 windows, standard constants) in `testkit`, used by SC-003 and by the browser-agreement check. No dependency.
- **Rationale:** About 60 lines; the workspace has none.
