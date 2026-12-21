# Implementation Plan: svggen

**Branch**: `028-svggen` | **Date**: 2026-12-21 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/028-svggen/spec.md`. The owner chose both routes, Author and Trace, for the first version.

## Summary

A new crate, `mbr-svggen`, makes images that are vector only.
- **Core:** the `SvgGenerator` port and the `VectorPolicy` checker. The checker parses the raw SVG and rebuilds it from an allow-list, so nothing outside the list (embedded rasters, `<foreignObject>`, scripts, handlers, external references) can reach a result. An `SvgDocument` can only come out of the checker.
- **Author route:** a language model writes the SVG, `resvg` renders it, a vision model critiques the render, and the model revises it; the best round wins. The models sit behind a small port, with an OpenAI-compatible adapter (which covers local servers too) and an Anthropic adapter.
- **Trace route:** a picture (an existing one, or one made by any `mbr-imagegen` generator in a flat style) is quantised to the requested palette and traced by `vtracer` into layered paths.
- **Tests:** an in-memory generator and a shared testkit, as in the image and video crates.

## Technical Context

**Language/Version**: Rust 2024, latest stable (1.100).

**Primary Dependencies**:
- core: `roxmltree` 0.21 (new), `quick-xml` 0.43, `thiserror`, `tokio-util` (cancellation), `bytes`;
- `render`: `resvg`/`usvg` 0.51 (new);
- `trace`: `vtracer` 1.0 (new), `image` 0.25, `mbr-imagegen` (port only);
- `author-*`: `reqwest` 0.13 with `rustls`, `serde_json`, `secrecy`.
All new crates are MIT or Apache-2.0 (`cargo deny` checks).

**Storage**: none.

**Testing**: `cargo nextest`; a hostile-SVG corpus for the checker; the shared testkit over `mem`, `author` with a scripted fake model, and `trace` with `MemImageGenerator`; model and GPU runs as ignored tests and quickstart steps.

**Target Platform**: any; the core and the checker also build for `wasm32` (no I/O), though no wasm package is in scope.

**Project Type**: Library crate.

**Performance Goals**: authored image under 60 s with 3 rounds; trace of an existing picture under 5 s at the default detail (SC-004).

**Constraints**: no `unsafe`; no default features; results under 200 KB (author) and 1 MB (trace, Medium); prompts aren't logged.

**Scale/Scope**: about 2,500 lines of code and tests, plus the guide.

## Constitution Check

| Principle | Check |
|---|---|
| I. Agnostic core + adapters | **Pass.** The core has the port, the types and the checker, with no vendor or model dependency. Each model provider is an adapter behind `LanguageModel`; the trace route reaches the image model only through `mbr-imagegen`'s port. |
| II. One line, one file | **Pass.** `MemSvgGenerator::default()` and each builder's `.finish()` work with defaults, except the model name, which the caller must give (R6). README, `llms.md` and `docs/guides/svggen.md` carry wiring examples. |
| III. Strictly linted | **Pass.** `#![forbid(unsafe_code)]`, `SvgError` is `#[non_exhaustive]`, `default = []`, pedantic clippy. API keys are `SecretString`. |
| IV. Test-first, deterministic | **Pass.** The checker corpus, the k-means quantiser (seeded), the round selection and the limits are tested before the code. Tests use a scripted fake model; nothing calls a network. |
| V. Observability | **Pass.** Spans `svggen.generate`, `svggen.revise`, `svggen.round` and `svggen.trace`, with route, rounds, scores and what the checker removed (contracts/api.md). |

There are no violations.

## Project Structure

### Documentation (this feature)

```text
specs/028-svggen/
├── spec.md
├── plan.md              this file
├── research.md          decisions R1–R10
├── data-model.md        requests, documents, provenance, policy
├── contracts/api.md     the public API and features
├── quickstart.md        how to validate
├── checklists/requirements.md
└── tasks.md             /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-svggen/
├── Cargo.toml          features: render, mem, testkit, author, author-openai, author-anthropic, trace
├── README.md, llms.md
├── src/lib.rs          port, Dyn form, re-exports
├── src/types.rs        SvgRequest, SvgRevision, VectorImage, Provenance, RouteOptions
├── src/error.rs        SvgError and codes
├── src/policy/         allow-lists, checker, rebuild, limits
├── src/render.rs       resvg to PNG, text outlining          (render)
├── src/mem.rs                                                 (mem)
├── src/testkit.rs      run_suite, ssim                        (testkit)
├── src/author/         loop, prompts, critique parsing, model port   (author)
│   ├── openai.rs                                              (author-openai)
│   └── anthropic.rs                                           (author-anthropic)
├── src/trace/          quantiser, vtracer presets, generator  (trace)
└── tests/
    ├── policy_corpus.rs + fixtures/hostile/*.svg, fixtures/clean/*.svg
    ├── author_loop.rs   scripted fake model
    ├── trace.rs         MemImageGenerator, palettes and caps
    └── live.rs          ignored: a real provider, Z-Image
docs/guides/svggen.md
Cargo.toml              [workspace.dependencies] mbr-svggen, roxmltree, resvg, usvg, vtracer
README.md crate table, llms.txt, CHANGELOG.md
```

**Structure decision**: One new crate in `crates/`. Its only internal dependency is `mbr-imagegen`'s port, under `trace`.

## Complexity Tracking

There are no violations to justify.
