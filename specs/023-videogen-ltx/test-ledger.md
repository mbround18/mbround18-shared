# GPU test ledger

## 2026-12-18: first `make test-gpu` run (T029, T035, T038)

- RTX 3090 Ti (24 GB, ~3 GB used by the desktop), driver 595.104, CUDA 12.0, 32 GB RAM, Rust 1.100.1.
- Built `--release` with `local-flash-attn` against candle 0.11.1 from crates.io. The flash kernels came from the shared `CANDLE_FLASH_ATTN_BUILD_DIR`, so the build took 2½ min.
- Model dir: `oxide-lab/LTX-Video-0.9.8-2B-distilled` (bf16 weights, T5-XXL GGUF Q5_K_M). For T038: Z-Image-Turbo, bf16 copy.
- Result: `local_gpu` **6 passed**, in 178 s; `shared_gpu` **1 passed**, in 410 s.

### Prompt→video and image→video (`local_gpu`)

| Test | Measured | Target |
|---|---|---|
| `conformance` (testkit happy path and `cancels_promptly`) | pass | — |
| `prompt_to_video_768x512x97_timing_and_memory` | 97 frames, 768 × 512: **13.3 s**, peak **16.9 GB** incl. desktop; ffprobe `h264` High, 97 frames, 24 fps, yuv420p | < 20 s, < 18 GB (SC-001) |
| `image_to_video_keeps_the_first_frame` | 97 frames, 768 × 512: **13.3 s**, peak **16.9 GB**; first-frame MAE **4.72** against the prepared input; same input and seed, same bytes | MAE ≤ 8 (SC-002) |
| `same_seed_same_bytes` | 49 frames, 512 × 512 in 4.6 s; same seed, same bytes | FR-010 |
| `cancel_after_step_2_stops_before_step_3` | `Cancelled`; the last step seen is 2; the next request succeeds | FR-008 |
| `too_long_a_clip_is_out_of_memory_and_recovers` | 257 frames at 1216 × 704: `OutOfMemory` after 38 s of denoising; the next 9-frame request succeeds | FR-014 |

Where the 13.3 s goes, with the description already encoded:

| Phase | Time |
|---|---|
| Denoising, 7 steps | 4.7 s (about 0.67 s a step) |
| VAE decode, tiled | 5.6 s |
| MP4 encode (CPU) | 3.0 s |

- Cold build: 8–9 s.
- **T5 on the CPU: 16.8 s** for a new description. That is over the 10 s threshold, so follow-up task T044 was added (below).
- Cached descriptions cost 0 s.

**Flash attention.** The first run used the chunked (unfused) attention path, because `local-flash-attn` did not yet reach the LTX port:

- Each step took 1.9 s and a clip 21.9 s, failing SC-001.
- Adding `candle_flash_attn::flash_attn` for the unmasked self-attention, as the spike did, brought denoising to 4.7 s and the clip to 13.3 s.
- With 0.9 s gone from the decode-plus-encode tail, that matches the spike's 11.6 s.
- `candle-flash-attn` became a direct optional dependency of `mbr-videogen`, enabled only by `local-flash-attn`.

**The out-of-memory test.** 257 frames at 768 × 512 *fits*. The test now asks for 257 frames at 1216 × 704 and raises `max_pixels` on the test generator to allow it.

### Image and video on one GPU (`shared_gpu`, SC-005)

The image and video generators share one `GpuLock::new(Residency::Exclusive).with_wait(120 s)`. Twenty requests alternate: 10 image requests (1024², 9 steps) and 10 video requests (49 frames, 768 × 512).

- Every request completed. None returned `OutOfMemory` or `Busy`.
- Peak **22.9 GB** incl. desktop (target < 23 GB).
- Each request's time includes waiting for the other generator's release, reload and job. In steady state it was about **37 s** per request either way.
- The first run measured 56 s. There, `release()` dropped the video generator's CPU-side T5 encoder too, so every switch to video re-read 3.4 GB and re-encoded the description (≈17 s).
- `release()` now frees only the transformer and the VAE. T5 and the encoding cache stay in RAM.

### Clips

`target/videogen-gpu/t2v-768x512.mp4` (fox, 1.44 MB) and `i2v-768x512.mp4` (022's 1024 stag picture, 1.44 MB) both decode cleanly with ffmpeg. A look at the first, middle and last frames:

- The fox trots towards the camera through lit snow; the trees and sun stay put.
- In the image→video clip the stag keeps its look from the first frame and walks right through the mist. Its antlers and coat hold together, and the prompt (the fox) did not pull the subject away from the picture.

### Browser check (T042)

Not run yet. Playwright here has only Chromium builds, which lack H.264, and the system Firefox 162 cannot be driven headless to play a clip. Owner to open both clips in Chrome, Firefox and Safari. Meanwhile ffprobe reports the clips as standard fast-start MP4: H.264 High, yuv420p, 24 fps. ffmpeg decodes them with no errors.

### Follow-ups

- **T044** (added): T5 encoding takes 16.8 s on the CPU, against the 10 s threshold. Options:
  - a smaller quant (Q4_K_M);
  - more threads for the GGUF matmuls;
  - encoding on the GPU while the transformer is not loaded.
  
  The cache hides it for repeated descriptions. The owner has been told.
- No LTX flash-attn path existed before this run; one is added now. Cross-attention to the text (masked) still uses the chunked path.

## 2026-12-19: T044, the T5 encode time

`tests/t5_real.rs`, CPU only, release, 34-token fox description. The reference is the embedding from the build before T044 (`85348cf`).

| Build | 128 tokens (padded) | 34 tokens (trimmed) | Worst token cosine against the reference |
|---|---|---|---|
| Before (dequantise every weight on one thread, each call) | 17.2 s | 14.9 s | — |
| `QMatMul`, integer dot products on 8-bit activations (rejected) | 3.0 s | 0.66 s | **0.52** trimmed, 0.90 padded |
| Parallel row-chunk dequantisation, f32 matmuls (shipped) | 11.9 s | **8.8 s** | **1.000000** |

- **`QMatMul` was rejected.** It is 20× faster, but it quantises the activations to 8 bits per 256-value block. T5-XXL's activations have large outliers, so the small values beside them are lost, and some token embeddings moved to a cosine of 0.5. That is too far from the encoding the clips were validated with.
- **The cost was one thread.** Profiling showed single-threaded dequantisation (about 108 ms per FFN weight) took most of the old 15 s. The shipped build dequantises each weight in row chunks on all cores, and its output matches the old path exactly.
- **Trimming is exact.** The pipeline now encodes only the description's own tokens, which matches the padded encode row for row.
- **Pipeline cost:** a new description now costs about 9 s, down from 16.8 s. That is under T044's 10 s threshold for a typical description. A description near the 128-token limit still takes about 12 s.
- **Remaining overhead:** 65 s of system time and 1.9 M page faults per run, from allocating fresh multi-MB buffers on every call, and dequantise threads contending with the matmul's own threads. A fused dequantise-and-multiply with reused buffers would cut this further.
