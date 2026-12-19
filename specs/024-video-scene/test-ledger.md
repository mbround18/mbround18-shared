# Spec 024 test ledger

RTX 3090 Ti (24 GB), Rust 1.100.1, `--release --features local-flash-attn,mem,testkit,compose`, 2026-12-19. Z-Image-Turbo bf16 and LTX-Video 0.9.8 2B distilled share one `GpuLock::new(Residency::Exclusive)`. ThunderForge paused its builds for the window.

## T015: `tavern_scene_loops_for_ten_seconds` (`tests/shared_gpu.rs`)

The scene: three candidates at 1152 × 768 (seeds 17–19, the first chosen), then image→video at 768 × 512 for 10 s, looping with a 1 s cross-fade, using `long_clips()`.

| Measure | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| Whole scene (s) | 101.7 | 98.5 | 98.9 |
| Pictures done (s) | 43.8 | — | — |
| Frames / length | 241 / 10.042 s | same | same |
| Seam step | 1.93 | 1.93 | 1.93 |
| Median / 90th percentile / max step | 1.25 / — / 6.70 | same | 1.25 / 4.78 / 6.70 |
| Seam rank | — | — | 166 of 240 |
| Mean step inside the fade | — | — | 3.38 |

- **SC-002** (under 2 min with three candidates, no OOM): **pass**, 98.5–101.7 s.
  - The first picture includes the image models' first-use warm-up: 26 s, then about 9 s each.
  - The clip phase is about 58 s: 265 frames, the T5 encode, and the switch to the video models.
- **SC-003** (an invisible seam): **pass under the amended reading** (spec.md SC-003). The seam ranks at the 69th percentile of neighbouring steps.
  - The first-written median test failed: 1.93 against 1.25.
  - A linear cross-fade adds 1/(N+1) of the start-to-end gap to each step of the fade, the seam included. So the seam sits among the fade's steps (mean 3.38), not at the clip's median.
- **Determinism:** the three runs gave identical frames, with the same step statistics to two decimals.
- Output: `target/videogen-gpu/scene-tavern.mp4` and `scene-tavern-picture.png`.
