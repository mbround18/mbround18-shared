# Tasks: svggen

**Input**: `specs/028-svggen/` (spec, plan, research R1–R10, data-model, contracts/api.md, quickstart)

**Tests**: The constitution requires test-first, so tests come before the code they cover. Nothing in the default suite calls a network or a GPU: authoring tests use a scripted fake model, tracing tests use `MemImageGenerator`. Live runs are `#[ignore]`; Z-Image runs need a GPU window agreed with ThunderForge.

## Phase 1: Setup

- [x] T001 Create `crates/mbr-svggen/` (`Cargo.toml`, `src/lib.rs` with `#![forbid(unsafe_code)]` and the crate doc header, `README.md`, `llms.md`). Features exactly as contracts/api.md: `default = []`, `render`, `mem`, `testkit`, `author` (needs `render`), `author-chat` (needs `author`; `author-anthropic` was dropped), `trace` (needs `render`). Add `roxmltree = "0.21"`, `resvg = "0.51"`, `usvg = "0.51"`, `vtracer = "1.0"` to the root `[workspace.dependencies]` (`mbr-svggen` itself is not listed there until a member uses it: the workspace warns on an unused entry); members use `{ workspace = true }`.
- [x] T002 [P] Check the new dependencies pass `make deny` (licences MIT/Apache-2.0/BSD-3-Clause) and `make deps-check`; record any `deny.toml` change in the commit.

## Phase 2: Foundational (blocks every story)

- [x] T003 [P] Write failing tests in `crates/mbr-svggen/tests/types.rs` for request validation, quoting data-model.md: `prompt` "1–4,000 characters after trimming"; `width`, `height` "16–4,096"; `style` "up to 8"; `Author { rounds: 1..=8 (default 3) }`; `Trace { palette: 2..=64 (default 16), detail: Low | Medium | High (default Medium) }`; `SvgRevision.instruction` "1–2,000 characters". Each failure is `SvgError::Invalid(field)` with code `invalid_request`.
- [x] T004 Implement `SvgRequest`, `SvgRevision`, flat `rounds`/`palette`/`detail` fields (not a `RouteOptions` enum; see data-model notes), `Detail`, `PolicyMode`, `VectorImage`, `Provenance`, `RoundRecord`, `Removed` in `crates/mbr-svggen/src/types.rs`, all `#[non_exhaustive]` with builders; `Debug` omits the prompt text (prints its length).
- [x] T005 [P] Implement `SvgError` in `crates/mbr-svggen/src/error.rs` (R9): variants and `code()` per contracts/api.md, reusing the image port's code strings (`invalid_request`, `generator_unreachable`, `cancelled`, `timeout`, `bad_output`) plus `policy_violation`, `too_complex`, `no_valid_round`, `unsupported`; unit tests for every code.
- [x] T006 Write the hostile corpus `crates/mbr-svggen/tests/fixtures/hostile/*.svg`, one file per case: `<image>` with a data URL and with an http URL; `<foreignObject>` with HTML; `<script>`; `onload`/`onclick`; external `href` on `<use>` and `<a>`; CSS `url(http…)` in `style` and in `<style>`; `@import`; `@font-face`; `<animate attributeName="href">`; `<set>`; a DTD with an entity; nesting 200 deep; 50,000 elements. And `fixtures/clean/*.svg`: shapes, paths, gradients, `use` of a local `#id`, `clipPath`, `mask`, a filter with `feGaussianBlur`, text.
- [x] T007 Write failing tests in `crates/mbr-svggen/tests/policy_corpus.rs`: in `Repair` mode every hostile file comes back without the hostile part, with a matching `Removed` entry, and the output re-checks clean (idempotent); in `Strict` mode each is `PolicyViolation`; the DTD case is refused in both modes; the depth and element cases are `TooComplex`; every clean file passes with `Removed` empty and the same elements and attributes.
- [x] T008 Implement `VectorPolicy` in `crates/mbr-svggen/src/policy/` (R2, R8): `allow.rs` (element, attribute and CSS property allow-lists; local `#id` only for `href`/`xlink:href` and `url()`), `check.rs` (parse with `roxmltree`, DTDs refused, walk with depth and count limits), `rebuild.rs` (write the kept tree with `quick-xml`), `css.rs` (reduce `style` and `<style>` to allowed properties). `SvgDocument` has a private constructor used only here. Make T007 pass.
- [x] T009 Implement the port in `crates/mbr-svggen/src/lib.rs`: `SvgGenerator` (with `revise` defaulting to `Unsupported`), `SvgGeneratorInfo`, `SvgGeneratorDyn`, `DynSvgGenerator`, and `traced` span helpers (`svggen.generate`, `svggen.revise` with route, rounds, best_round, score, removed, bytes; no prompt), following `crates/mbr-imagegen/src/lib.rs`.
- [x] T010 [P] Implement `render_png` and text outlining in `crates/mbr-svggen/src/render.rs` (`render`, R3), with a shared `fontdb` loaded once; tests: a clean fixture renders at 256 and 4096 px, the same document renders byte-identical twice, `outline_text` leaves no `<text>`.
- [x] T011 [P] Implement `ssim` (grayscale, 8 × 8 windows, R10) and `run_suite` in `crates/mbr-svggen/src/testkit.rs`. The suite checks: validation errors, cancel before start returns `Cancelled`, every result re-checks clean under `VectorPolicy` in `Strict` mode, the preview's size matches the request, provenance names the route. Unit tests for `ssim` (identical = 1.0, inverted < 0.1).
- [x] T012 [P] Implement `MemSvgGenerator` in `crates/mbr-svggen/src/mem.rs` (fixed clean SVG scaled to the view box, a preview when `render` is on) and run `run_suite` against it in `crates/mbr-svggen/tests/mem.rs` (US4).

**Checkpoint**: the port, checker, renderer, mem generator and suite work; nothing has a model yet.

## Phase 3: User Story 1 - A designed vector image from a description (P1)

**Goal**: The Author route. **Independent test**: the suite and the loop tests pass with a scripted fake model; the live run (T019) gives ten vector-only SVGs.

- [x] T013 [P] [US1] Write failing tests in `crates/mbr-svggen/tests/author_loop.rs` with a `ScriptedModel` (returns queued replies, records requests): 3 rounds return the best-scored round, not the last; a reply with no SVG block is retried once with the parse error in the prompt, and a second failure is a failed round; all rounds failing is `NoValidRound`; a reply with an `<image>` is repaired and the removal is in provenance (or `PolicyViolation` in `Strict`); a critique that isn't valid JSON scores the round 0 and continues; cancel between rounds returns `Cancelled`; the critic request carries the rendered PNG; the author is told the view box, palette and size budget.
- [x] T014 [US1] Implement the model port in `crates/mbr-svggen/src/author/model.rs`: `LanguageModel` (`complete(Vec<Message>, CancellationToken) -> Result<String>`), `Message`, `Role`, `Part::{Text, Png}`.
- [x] T015 [US1] Write the prompts in `crates/mbr-svggen/src/author/prompts.rs` (R5): author system prompt (view box, named groups, palette from style hints, no raster or external content, size budget, one fenced block), critic prompt (score 1–10 and issues as JSON), revise prompt. Snapshot-test the rendered prompts.
- [x] T016 [US1] Implement `AuthorGenerator` in `crates/mbr-svggen/src/author/mod.rs`: builder (`author`, optional `critic` defaulting to the author model, `rounds`), the loop (write, check, render, critique, revise), fenced-block extraction, best-round selection, `svggen.round` spans, provenance. Make T013 pass and run `run_suite` against it.
- [x] T017 [P] [US1] Implement `ChatCompletions` in `crates/mbr-svggen/src/author/chat.rs` (`author-chat`): `/v1/chat/completions` with text and `image_url` data parts, `SecretString` key, timeout, errors mapped to `Unreachable`/`Timeout`/`BadOutput`; tests against `wiremock` (already a workspace dependency) as a dev-dependency.
- [x] T018 [P] [US1] ~~Implement `Anthropic`~~ Dropped by the owner (2026-12-21): authoring runs on a local model on the GPU, through T017's OpenAI-compatible adapter.
- [x] T019 [US1] Add the ignored live test `crates/mbr-svggen/tests/live.rs::author_ten_prompts`: the ten-prompt set (poster, icon, logo, landscape, character, diagram, isometric room, pattern, badge, illustration) through a provider chosen by env vars (`SVGGEN_PROVIDER`, `SVGGEN_MODEL`, key from `.env`), 3 rounds; asserts vector-only, under 200 KB, under 60 s each; writes results to a directory given by `SVGGEN_OUT`.

**Checkpoint**: US1 works with any provider.

## Phase 4: User Story 2 - Vector art from the image model's picture (P1)

**Goal**: The Trace route. **Independent test**: tracing tests pass offline; spike stills trace within limits.

- [x] T020 [P] [US2] Write failing tests in `crates/mbr-svggen/tests/trace.rs`: a 4-colour synthetic picture at palette 4 gives exactly ≤ 4 fill colours; palette N is never exceeded on a gradient picture; the same seed gives the same SVG; a noisy picture at High over the path cap retries at Medium and records it, and over the cap at Low is `TooComplex`; SSIM between a synthetic flat picture and its trace's render is ≥ 0.9; a description goes to the `MemImageGenerator` with the style suffix and the requested size.
- [x] T021 [US2] ~~Implement the seeded k-means quantiser~~ Not needed: `vtracer` 1.0's `max_colors` caps the palette ("at most this many"), which T020's palette tests check. See research R4's update.
- [x] T022 [US2] Implement the detail presets and the `vtracer` call (stacked, spline) in `crates/mbr-svggen/src/trace/vtrace.rs`, then pass the output through `VectorPolicy` with the trace limits from R8 ("Low 300 KB / 500 paths, Medium 1 MB / 2,000, High 3 MB / 8,000", depth 4).
- [x] T023 [US2] Implement `TraceGenerator` and `trace_picture` in `crates/mbr-svggen/src/trace/mod.rs`: builder with `images(DynImageGenerator)`; `generate` makes the picture with the style suffix (R7) then traces; `trace_picture` takes PNG or JPEG bytes; `svggen.trace` span; provenance with palette, detail used and path count. Make T020 pass and run `run_suite` against it.
- [x] T024 [US2] Add ignored live tests in `crates/mbr-svggen/tests/live.rs`: `trace_spike_stills` (stills from a directory in `SVGGEN_STILLS`, Low and Medium; SSIM ≥ 0.8 at Medium, under 5 s, under 1 MB) and `trace_ten_prompts` over Z-Image pictures of the ten prompts (made beforehand with `mbr-imagegen`'s local generator in a GPU window with ThunderForge, read from `SVGGEN_PICTURES`, so the test build doesn't pull candle in).

**Checkpoint**: both P1 stories work.

## Phase 5: User Story 3 - Iterate on a result (P2)

**Goal**: `revise` on the author route. **Independent test**: three revisions keep the untouched groups.

- [x] T025 [P] [US3] Write failing tests in `crates/mbr-svggen/tests/revise.rs` with `ScriptedModel`: the revise prompt holds the current SVG and the instruction; the result is checked; a helper compares `<g id>` subtrees, and the scripted revision that changes only `sky` passes while one that also changes `bird-1` is reported in the test; `TraceGenerator::revise` returns `Unsupported`.
- [x] T026 [US3] Implement `AuthorGenerator::revise` in `crates/mbr-svggen/src/author/mod.rs` (one author call by default, then critique rounds if `rounds` > 1); export the group-comparison helper from `testkit`.
- [x] T027 [US3] Extend `tests/live.rs::author_ten_prompts` with three revisions on the poster ("make the sky warmer", "remove the second bird", "thicker outlines").

## Phase 6: User Story 4 - Swap or fake the generator in tests (P2)

Mostly delivered in Phase 2 (T011, T012).

- [x] T028 [US4] Add an example `crates/mbr-svggen/examples/swap.rs` that takes a `DynSvgGenerator` and works with `MemSvgGenerator`, and a doc test in `src/lib.rs` showing the one-line wiring.

## Phase 7: Polish & cross-cutting

- [x] T029 [P] Write `docs/guides/svggen.md`: both routes with when to use which, the vector-only guarantee and what it removes, the policy modes, limits, providers (cloud and local servers; prompts leave the machine only with a remote provider), tracing presets, and costs from the quickstart runs.
- [x] T030 [P] Add `mbr-svggen` to the README crate table, `crates/mbr-svggen/README.md` and `llms.md` wiring examples, then `make llms`; add an `Added` entry to `CHANGELOG.md`.
- [ ] T031 Run the quickstart steps 2–5: trace the spike stills, Z-Image traces (GPU window), the author ten-prompt set with one provider, the Playwright browser-agreement check (SSIM ≥ 0.95) and opening five results in Inkscape. Record results in `specs/028-svggen/quickstart.md`.
- [ ] T032 Owner rating (quickstart step 6): serve both routes' results in a gallery on the LAN, as for spike 025; record the ratings and the recommended models in the guide.
- [x] T033 Run the full gate: `make fmt-check llms-check templates-check lint doc check-features deps-check deny test`.

## Dependencies

- Phase 1 → Phase 2 → US1 and US2 (independent of each other) → US3 (needs US1) → Polish.
- US4 is done within Phase 2 plus T028.
- Within a phase, tests come before the code that makes them pass.

## Parallel examples

- Phase 2: T003, T005, T010, T011 together after T001; T006 and T007 before T008.
- US1: T017 and T018 in parallel once T014 is in.
- US1 and US2 can run in parallel after Phase 2.

## Implementation strategy

- **MVP:** Phases 1–2 plus US2 (Trace): fully local, no provider needed, and proves the vector-only guarantee end to end.
- Then US1 (Author), US3, and polish with the owner's rating round.
