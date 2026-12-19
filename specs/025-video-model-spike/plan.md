# Implementation Plan: Spike: the next local video model (LTX-Video 13B vs Wan 2.2)

**Branch**: `025-video-model-spike` | **Date**: 2026-12-19 | **Spec**: [spec.md](spec.md)
**Input**: Feature specification from `specs/025-video-model-spike/spec.md`

## Summary

Measure three models on this RTX 3090 Ti and have the owner rate them blind. The models are LTX-Video 0.9.8 2B distilled (shipped), LTX-Video 0.9.8 13B distilled, and Wan 2.2 TI2V-5B. The spike then recommends one, with the cost of a port.

- **The 13B** runs through `mbr-videogen`'s own LTX port, with a 13B preset and the official fp8 weights converted to bf16 one layer at a time on the GPU (research R1, R2).
- **Wan** runs with its official reference code in a throwaway Python environment outside the repository (R3).
- **The comparison:** five shots, each made from a description alone and from one shared still, at 121 frames (5.04 s, 24 fps), are tiled A/B/C into one comparison video each. The owner rates them before the key is revealed (R4, R5).
- **Output:** a ledger and a recommendation, committed under `specs/025-video-model-spike/`.
- **Nothing ships.** The spike code lives on a branch that is never merged (R8).

## Technical Context

**Language/Version**: Rust 1.100.1 (the spike harness on the crate's LTX port); Python 3.12 via `uv`, only for the Wan reference, outside the repository.
**Primary Dependencies**: `mbr-videogen` (`local-flash-attn`), `mbr-imagegen` (`local-flash-attn`) for the stills; the `Wan-Video/Wan2.2` reference at a pinned commit; `ffmpeg` for tiling.
**Storage**: model files under `~/.cache/huggingface` and `~/development/spikes/`, about 64 GB more; outputs under `~/development/spikes/025/`.
**Testing**: no shipped code, so no new tests. Each harness step is checked by its output: tensor-name and shape match for the 13B, a decoded first frame for every clip, and ffprobe frame counts.
**Target Platform**: Linux, an RTX 3090 Ti (24 GB, about 3 GB used by the desktop), 32 GB RAM, CUDA 12.0.
**Project Type**: a spike, producing a decision document.
**Performance Goals**: none to meet; measured and reported. Wan clips over 10 minutes are still rated (spec edge case).
**Constraints**:
- Every GPU window is cleared with ThunderForge first.
- Downloads come only from official repositories, with SHA-256 recorded.
- Nothing downloaded and no reference code goes into the repository.
- GPU time is about 2.5–3 hours in at least three windows (R7).
**Scale/Scope**: 3 models × 5 shots × 2 modes at 768 × 512, plus Wan and LTX at native size: about 50 clips, about 20 comparisons, one sitting for the owner.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Principle | Effect on this spike | Status |
|---|---|---|
| I. Agnostic core + adapters | No port or adapter change; the harness calls the existing port. | Pass |
| II. Adoptable in one line | Nothing new ships. | N/A |
| III. Modern Rust, strictly linted | The harness branch is never merged; it still builds with the workspace lints so a later spec can lift code from it. | Pass |
| IV. Test-first and deterministic | Nothing ships, so there are no tests. Fixed seeds and a seeded label shuffle keep runs repeatable (repeat runs gave identical frames in 024). | Pass (justified) |
| V. Observability | The harness uses the crate's existing `videogen.*` spans and phase events for its timings. | Pass |
| Licensing | The ledger records each model's terms (FR-008). Wan is Apache-2.0; LTX is the LTXV Open Weights License, as for the 2B. | Pass |

Re-checked after Phase 1: no change.

## Project Structure

### Documentation (this feature)

```text
specs/025-video-model-spike/
├── spec.md
├── plan.md               # this file
├── research.md           # R1–R8
├── data-model.md         # shot, run, comparison, rating, recommendation
├── quickstart.md         # how to run each phase
├── contracts/
│   └── ledger.md         # the ledger's and the rating sheet's formats
├── ledger.md             # filled during the spike
├── recommendation.md     # the outcome
└── tasks.md              # /speckit-tasks
```

### Source code (never merged)

```text
branch 025-spike-code (git worktree at ../mbround18-crates-025-spike)
crates/mbr-videogen/src/local/ltx/config.rs   # + ltxv_098_13b_distilled() preset
crates/mbr-videogen/src/local/pipeline.rs     # + fp8 weights, converted per layer; drop the transformer before decode
crates/mbr-videogen/examples/spike025.rs      # stills | ltx <preset> | probe-13b (list tensor names/shapes)

~/development/spikes/025/                      # outside the repository
├── shots.toml          # the fixed shot list (copied from data-model)
├── stills/             # one PNG per shot and aspect
├── runs/<model>/<shot>-<mode>-<size>.mp4 + .json
├── compare/<shot>-<mode>-<size>.mp4          # A|B|C tiles
├── key.json            # label → model, sealed until ratings are in
└── wan22/              # uv venv, Wan2.2 checkout at a pinned commit, run script
```

**Structure decision**:
- The spike code lives on a separate, never-merged branch in a worktree.
- The measurement outputs live outside the repository.
- Only the documents in `specs/025-video-model-spike/` merge.

## Phases

1. **Prepare (no GPU).**
   - Create the worktree and branch.
   - Download, from the official repositories: the 13B fp8 file (15.7 GB) and Wan TI2V-5B (about 34 GB). Record their SHA-256 against the repositories' LFS ids.
   - Set up the Wan venv, write `shots.toml`, and add the 13B preset and fp8 loading.
   - `probe-13b` checks that the tensor names and shapes match the preset.
2. **Window 1 (about 30 min).** Make the stills; run the 2B baseline; run the 13B route 1, falling back per R2; check sharing with Z-Image (R6).
3. **Window 2 (about 45 min).** Wan at 768 × 512, both modes.
4. **Window 3 (about 90 min).** Wan at 1280 × 704; LTX at native size where it differs.
5. **Compare.** Tile the comparisons, send them to the owner, and collect the ratings blind (R5).
6. **Decide.** Reveal the key, fill the ledger, and write `recommendation.md` with the port estimate. Then save the spike branch as a patch, delete the branch and worktree, and list what is left under `~/development/spikes/025/` (SC-005).

## Complexity Tracking

| Deviation | Why needed | Simpler alternative rejected because |
|---|---|---|
| A Python environment for Wan | No Rust port exists; the reference is the fair baseline. | Porting Wan before knowing it is better would be the cost the spike exists to avoid. |
| A never-merged code branch | The 13B needs a preset and fp8 loading to be measured as it would ship. | Running the 13B through the reference port would measure a different implementation. |
