# Implementation Plan: mbr-imagegen, an image-generation port with ComfyUI and in-memory adapters

**Branch**: `019-mbr-imagegen` | **Date**: 2026-12-18 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/019-mbr-imagegen/spec.md`

## Summary

Move the generic half of ThunderForgeVTT's `thunderforge-imagegen` into one shared crate, `mbr-imagegen`: the port (`ImageGenerator` plus the cloneable `DynImageGenerator` handle that is also an `mbr_health::HealthCheck`), the ComfyUI adapter (`comfyui` feature), the deterministic in-memory generator (`mem` feature), the API-format workflow loader (always on) and a conformance suite (`testkit` feature) that both adapters pass. The baseline's `async_trait` port, `_thunderforge` statement, `protocol` and `worker` modules stay behind. Every ThunderForge test of the moved parts comes along or is accounted for in [test-ledger.md](test-ledger.md).

## Technical Context

**Language/Version**: Rust, edition 2024, MSRV 1.99.1 (toolchain 1.100.1)

**Primary Dependencies**: `mbr-health` (health contract), `serde_json`, `sha2`, `hex`, `bytes`, `thiserror`, `tracing`, `tokio` (`time`, `macros`), `tokio-util` (`CancellationToken`), `getrandom` (seed); `comfyui` adds `reqwest` (rustls), `rustls` (aws-lc-rs provider) and `url`. All are already workspace dependencies (SC-008).

**Storage**: N/A

**Testing**: `cargo test -p mbr-imagegen --all-features`. In-memory runs use Tokio's paused clock; the ComfyUI adapter runs against a local axum fake on `127.0.0.1:0` with millisecond poll intervals. Tracing output is captured with a `tracing-subscriber` writer for the leak test (SC-005).

**Target Platform**: Linux, macOS and Windows hosts that run ComfyUI; no WASM target.

**Project Type**: Library crate in the Cargo workspace.

**Performance Goals**: Cancellation observed within 100 ms (SC-002); the result buffer never exceeds the byte cap (SC-004).

**Constraints**: Offline, deterministic tests (SC-006); no new licence, ban or advisory exceptions (SC-008); no prompt, address or image bytes in errors or telemetry (FR-005, FR-009).

**Scale/Scope**: About 1,000 lines of library code plus tests; one vendor adapter.

## Constitution Check

| Principle | How this plan satisfies it |
|---|---|
| I. Agnostic core + adapters | The port, types and loader need no feature and no HTTP. ComfyUI is an adapter behind `comfyui`; the in-memory reference adapter is `mem`. One crate instead of sibling crates is a recorded deviation (Complexity Tracking). |
| II. Adoptable in one line | README and `llms.md` wiring examples compile as doctests; `llms.txt`, the README catalogue and `docs/guides/imagegen.md` list the crate. The adapter is built from explicit values, so no env-var builder; see research R8. |
| III. Modern Rust | Native `async fn` in the trait with `+ Send` futures; `dyn` only at `DynImageGenerator`. `#![forbid(unsafe_code)]`, `#[non_exhaustive]` `thiserror` errors, no default features. |
| IV. Test-first, deterministic | `testkit::conformance` runs against both adapters; paused clock for `mem`; a local fake instead of a real ComfyUI; no sleeps on the real clock beyond the fake's millisecond polls. |
| V. Observability | Spans `imagegen.generate` and `imagegen.health`, events under `imagegen.comfyui.*`, nothing initialised; health through `mbr-health`. |

Gate: passes, with the one deviation below.

## Project Structure

### Documentation (this feature)

```text
specs/019-mbr-imagegen/
├── plan.md            # this file
├── research.md        # decisions R1–R10
├── data-model.md      # types and validation
├── quickstart.md      # how to validate
├── contracts/
│   └── mbr-imagegen.md
├── test-ledger.md     # baseline tests → new tests (FR-003)
└── tasks.md           # /speckit-tasks
```

### Source Code (repository root)

```text
crates/mbr-imagegen/
├── Cargo.toml          # features: comfyui, mem, testkit; no defaults
├── README.md
├── llms.md
├── src/
│   ├── lib.rs          # port, DynImageGenerator, HealthCheck, traced(), seeds, fingerprint
│   ├── error.rs        # GenerateError, codes, redaction helpers
│   ├── types.rs        # GenerateRequest (validate), GeneratedImage, GeneratorInfo
│   ├── workflow.rs     # Workflow, Fill, WorkflowError, placeholders
│   ├── comfyui.rs      # ComfyUi, ComfyUiConfig (feature comfyui)
│   ├── mem.rs          # MemGenerator (feature mem)
│   └── testkit.rs      # conformance suite (feature testkit)
└── tests/
    ├── workflow.rs     # US3, SC-003
    ├── mem.rs          # US1 + conformance over mem
    ├── comfyui.rs      # US2 + conformance over the fake ComfyUI
    ├── leaks.rs        # SC-005
    ├── health.rs       # US1 scenario 6 (mbr-health registry)
    └── support/fake_comfyui.rs
docs/guides/imagegen.md
```

**Structure Decision**: One library crate under `crates/`, following `mbr-mail`.

## Complexity Tracking

| Violation | Why needed | Simpler alternative rejected because |
|---|---|---|
| Adapters in one crate behind features rather than `mbr-imagegen-core` + `mbr-imagegen-comfyui` (Principle I) | Owner-confirmed 2026-12-17. One vendor adapter of a few hundred lines; its only extra dependencies (`reqwest`, `url`, `rustls`) are already in the workspace. | Two crates double the docs, catalogue and release surface for one adapter. The port stays vendor-free because `comfyui` is off by default, which is what the principle protects. |
| A third feature, `testkit`, beyond the spec's `comfyui` and `mem` (FR-001) | FR-011 requires an exported conformance suite that a consumer's own adapter can run without the in-memory generator. | Putting the suite under `mem` would force a consumer to compile the fake to test their own adapter. |
