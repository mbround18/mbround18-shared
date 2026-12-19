# Quickstart: validating mbr-videogen (spec 023)

How to prove the feature works. API details are in `contracts/rust-api.md`; rules are in `data-model.md`.

## 1. Without a GPU (CI and any machine)

```sh
make test     # includes mbr-videogen with its CPU-safe features: mem, testkit, local
make lint doc check-features
```

Expected:
- The conformance suite passes against `MemVideoGenerator` (SC-003).
- Validation passes, including frame counts naming the nearest valid ones (US2-2), along with cropping, tile layout and the error-code table matching `GenerateError` (R6).
- The `GpuLock` residency tests pass with fake releasers (R7).
- The MP4 encoder round-trip passes: 9 synthetic frames → `encode_mp4` → `rusty_h264-decoder` (dev-dependency) gives ≥ 35 dB PSNR, with `moov` before `mdat`.
- The SC-007 leak test passes. All of it gives the same result on 10 runs (SC-006).

## 2. On the GPU (by hand, after agreeing a window with the ThunderForge session)

Prerequisites:
- the LTX model directory from the spike: `ltxv-2b-0.9.8-distilled.safetensors` and `text_encoder_gguf/` with the Q5_K_M GGUF and `tokenizer.json`;
- 022's Z-Image bf16 directory, for the shared-GPU test.

```sh
export MBR_VIDEOGEN_MODEL_DIR=~/.cache/huggingface/hub/models--oxide-lab--LTX-Video-0.9.8-2B-distilled/snapshots/<rev>
export MBR_IMAGEGEN_MODEL_DIR=~/development/spikes/zimage-bf16
make test-gpu     # now runs mbr-imagegen and mbr-videogen GPU tests
```

| Test | Expected |
|---|---|
| conformance on `LocalVideoGenerator` | passes |
| prompt→video 97 f, 768 × 512 | generate < 20 s, peak < 18 GB incl. desktop (SC-001); 97 frames, `video/mp4`, H.264 High |
| image→video, same size | same bounds; first-frame MAE ≤ 8 against the resized input (SC-002) |
| same seed twice | identical bytes (US1-3) |
| cancel mid-run | `Cancelled` before the next step; next request succeeds (US1-4) |
| 257 frames with `max_frames(257)` | `OutOfMemory`; next request succeeds (FR-014) |
| shared GPU, `Exclusive`, 20 interleaved image/video requests | all complete or `Busy`; no `OutOfMemory` (SC-005); switch costs recorded |
| T5 encode-only time | recorded; > 10 s triggers R2's GPU-per-request follow-up |

Results go in `specs/023-videogen-ltx/test-ledger.md`. Clips are written to `target/videogen-gpu/`.

## 3. In browsers (SC-004)

Open `target/videogen-gpu/t2v-768x512.mp4` and `i2v-768x512.mp4` in the current Chrome, Firefox and Safari, on any Mac or iPhone; Safari needs no AV1 hardware for H.264. Each plays without plugins. Record the browser versions in the ledger.
