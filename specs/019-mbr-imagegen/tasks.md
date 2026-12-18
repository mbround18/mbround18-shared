# Tasks: mbr-imagegen

**Input**: [plan.md](plan.md), [research.md](research.md), [data-model.md](data-model.md), [contracts/mbr-imagegen.md](contracts/mbr-imagegen.md)

Tests come first in each phase (Constitution IV). `[P]` marks tasks that can run in parallel.

## Phase 1: Setup

- [ ] T001 Create `crates/mbr-imagegen/Cargo.toml` (features `comfyui`, `mem`, `testkit`, no defaults; workspace deps only) and a `src/lib.rs` stub; confirm `cargo check -p mbr-imagegen` builds with no features and with all of them.

## Phase 2: Foundational (port, types, errors)

- [ ] T002 [P] Tests in `tests/port.rs`: stable codes, fingerprint, `validate()` field names, redaction of the prompt and the address with a 200-character bound, `Debug` without prompt text.
- [ ] T003 Implement `src/error.rs`, `src/types.rs`, and the port, `ImageGeneratorDyn`, `DynImageGenerator`, `HealthCheck` impl, `traced()` and seeds in `src/lib.rs`.

## Phase 3: US3, the workflow loader (P2, but the ComfyUI adapter depends on it)

- [ ] T004 [P] [US3] Tests in `tests/workflow.rs`: typed fill, 24 hostile descriptions (SC-003), the six refusals, a named output node, `_` metadata, a placeholder inside a longer string, fingerprint stability.
- [ ] T005 [US3] Implement `src/workflow.rs`.

## Phase 4: US1, the in-memory generator and the conformance suite (P1) — MVP

- [ ] T006 [P] [US1] Tests in `tests/mem.rs` (baseline mem tests, paused clock) and `tests/health.rs` (the `mbr-health` registry turns not ready when the generator is unreachable).
- [ ] T007 [US1] Implement `src/testkit.rs` (conformance checks) and `src/mem.rs`; run the conformance suite over `MemGenerator`.

## Phase 5: US2, the ComfyUI adapter (P1)

- [ ] T008 [P] [US2] Fake ComfyUI in `tests/support/fake_comfyui.rs`, and tests in `tests/comfyui.rs`: baseline tests, path prefix, no `$seed`, cap sweep (SC-004), unreadable queue, cancel before submit, hung-server timeout, conformance.
- [ ] T009 [US2] Implement `src/comfyui.rs`.

## Phase 6: Cross-cutting

- [ ] T010 [P] `tests/leaks.rs`: marker prompt and marker address through every error path; no marker in `Display`, `Debug` or captured tracing output (SC-005).
- [ ] T011 [P] README (doctest wiring example), `llms.md`, `docs/guides/imagegen.md`, README catalogue row, `llms.txt` / `llms-full.txt` (`make llms`), CHANGELOG entry.
- [ ] T012 Gate: `cargo test -p mbr-imagegen --all-features` (10 runs, SC-006), clippy `-D warnings`, `cargo doc`, `cargo deny check`, `make llms-check`; no-feature build has no reqwest.
