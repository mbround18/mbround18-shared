# Research: mbr-videogen (spec 023)

Phase 0 of the plan. Every decision below was checked on this machine on 2026-12-18, either in the spike (`spike.md`) or in a short probe run while planning.

## R1. Port `candle-video`'s LTX code onto crates.io candle; don't depend on it

- **Decision**: Copy and adapt the LTX-Video modules from `candle-video` (`c2d209b`) into `mbr-videogen`, building against candle 0.11.1 from crates.io. Keep the Apache-2.0 notice (FR-020). The sources to port are:
  - `ltx_transformer.rs`, 1.3k lines;
  - `vae.rs`, 2.5k lines;
  - `scheduler.rs`, 0.7k lines;
  - `quantized_t5_encoder.rs`, 0.7k lines;
  - the parts of `configs.rs`, `weight_format.rs` and `t2v_pipeline.rs` the 0.9.8 distilled preset uses.
- **Rationale**:
  - `candle-video` is not on crates.io, and it pins a git fork of candle, which `deny.toml` forbids (`allow-git = []`).
  - **Probe**: a copy of the whole `candle-video` library, re-pointed at crates.io candle 0.11.1, type-checks with **zero errors** once the fork-only `wgpu`/`vulkan` features are removed. The LTX code uses no fork API.
  - Its 3D causal convolution is built from 2D convolutions (`LtxVideoCausalConv3d`), so it needs no conv3d kernel.
  - Its only `unsafe` is `VarBuilder::from_mmaped_safetensors`, four calls in total. 022's safe streaming loader replaces them, so the port can keep `#![forbid(unsafe_code)]`.
- **Alternatives considered**:
  - A git dependency on `candle-video`: banned by policy, and it would bring two candle versions into one build.
  - Upstreaming LTX into candle first: right in the long run (proposal in R10), but it would block this spec on an outside review.
  - Wan 2.x: listed as a later adapter in the spec.

## R2. Text encoder: quantised T5-XXL on the CPU, kept loaded, with encodings cached

- **Decision**: Load `t5-v1_1-xxl-encoder-Q5_K_M.gguf` (3.3 GB) once, on the CPU, through candle's safe GGUF reader. Keep it loaded for the generator's lifetime, and cache encodings in an LRU keyed by the SHA-256 of the description, as 022 does. The tokenizer is `text_encoder_gguf/tokenizer.json`.
- **Rationale**:
  - The spike's cold run spent 36.5 s of 55 s in "T5 load + encode". Most of that is a one-off load; after it, encoding a single 128-token description is short.
  - Running T5 on the CPU keeps it off the GPU budget: SC-001's 18 GB includes the desktop's 3 GB. Q5 T5 on the GPU would add 3.3 GB, giving about 19.1 GB; bf16 would add 9.5 GB.
  - The GGUF uses llama.cpp tensor names (`enc.blk.N.*`, `token_embd.weight`), which candle's own `quantized_t5` does not read. That is why `candle-video` carries its own encoder, and why we port it.
- **To measure in the first GPU window**: encode-only time with T5 loaded. If it exceeds 10 s for a 128-token description, add a GPU-per-request mode, behind a `TextEncoderPlacement` setting only then: load to GPU, encode, free before denoising.
- **Alternatives considered**: bf16 T5 on the GPU (doesn't fit next to LTX within SC-001); loading T5 per request (pays the load on every request).

## R3. Clip format: H.264 in MP4, encoded in pure Rust

- **Decision**:
  - Encode with `rusty_h264-encoder` 0.17 (BSD-2-Clause), with `default-features = false, features = ["std", "asm"]`.
  - Mux with `muxide` 0.5 (MIT OR Apache-2.0), with `default-features = false`, fast-start on.
  - Output content type `video/mp4`, profile High, 4:2:0, average-bitrate mode.
- **Rationale**:
  - **SC-004 needs Safari.** Safari plays AV1 only on Apple hardware that has an AV1 decoder (M3, A17 Pro and later), and Apple has not shipped a software AV1 decoder for video. Sources: [Bitmovin](https://bitmovin.com/apple-av1-support), [TestMu](https://www.testmuai.com/learning-hub/av1-browser-support/). H.264 in MP4 plays in every current browser.
  - **Probe** (97 frames, 768 × 512, the spike's fox clip, 3 Mb/s, GOP 48): Balanced gives **41.0 dB** luma PSNR in **2.0 s** of encoding and a **1.54 MB** file. libx264 gives 40.6 dB at 1.52 MB. ffmpeg decodes every frame without error, with stream `h264 High yuv420p 24/1, 97 frames`. The GIF the spike wrote was 22 MB.
  - **No C**: `rusty_h264-encoder` and `-common` are `forbid(unsafe_code)`. The `asm` feature adds `rusty_h264-accel`: Rust SIMD intrinsics, the crate's only `unsafe`, with an audited inventory (`UNSAFE.md`). It makes encoding 3.5× faster (2.0 s against 6.9 s). Our own crate stays `forbid(unsafe_code)`.
  - **Default features must be off**. The encoder's default `global-alloc` installs a global allocator, which a library must never do. `muxide`'s default `cli` pulls in `clap` and `indicatif`.
  - With features off, the dependency tree adds `rusty_h264-{encoder,common,accel}`, `muxide`, `safe_arch`, `wide`, `anyhow`, `serde_json` and `thiserror`. The licences are BSD-2, MIT and Apache, all on the allow-list. There is no `ring`. MSRVs are 1.85 and 1.86, below ours.
- **Caveats found in the probe**:
  - In constant-QP mode (`bitrate = 0`), the encoder's first output is empty, and `muxide` rejects an empty frame. Use average-bitrate mode, and skip empty outputs whatever the mode.
  - The crates are young: `rusty_h264` was first published 2026-06, with releases about monthly. Pin `=0.17.x`; Renovate proposes updates.
- **Alternatives considered**:
  - AV1 with `rav1e` (pure Rust, mature): fails SC-004 on most Safari devices. It could be a later, optional format.
  - `less-avc`: lossless PCM only, about 57 MB per clip.
  - `openh264`: C++, excluded by FR-012.
  - GIF: 256 colours, 22 MB.
  - Animated WebP: there's no pure-Rust lossy animated encoder.

## R4. Image→video: per-token timesteps with a clean first latent frame

- **Decision**:
  - Resize and centre-crop the input picture to the clip size.
  - Encode it with the LTX VAE as one latent frame, and place it at latent frame 0.
  - Build a conditioning mask (1 for frame-0 tokens, 0 elsewhere). Give each token the timestep `t · (1 − mask)`, so the conditioned tokens are clean.
  - After each scheduler step, put the conditioned tokens back, as LTX's reference conditioning pipeline does.
  - Add the small conditioning noise from the 0.9.8 distilled configuration (`image_cond_noise_scale`). Confirm its value against the reference config while porting, and record it in `data-model.md`.
- **Rationale**: `candle-video` is prompt→video only. Its transformer takes one timestep per clip (`[B]`, `ltx_transformer.rs:1033`). The port extends the time embedding and the block modulation to accept `[B, N]` per-token timesteps; prompt→video passes the same value for every token. This is a contained change to three places: the time embedding, the blocks' scale/shift, and the final modulation.
- **SC-002 measure**: the mean absolute error of the decoded first frame against the resized input, averaged over RGB on a 0–255 scale. The target is **≤ 8**, set in the first GPU window and recorded in `test-ledger.md`.
- **Alternatives considered**: putting the image in as a fully noised first frame with a strong prompt. That doesn't keep the first frame and fails acceptance scenario US1-1.

## R5. A new crate, `mbr-videogen`, not a feature of `mbr-imagegen`

- **Decision**: New crate `crates/mbr-videogen`:
  - **core** (no features): the `VideoGenerator` port and its types;
  - `mem` and `testkit`;
  - `local`, `local-cuda`, `local-flash-attn` for the LTX adapter.
  - `local` depends on `mbr-imagegen` (feature `local`) for the shared GPU pieces (R7).
- **Rationale**, as the constitution requires:
  - It's a different port: the request and result differ, and so does the output format.
  - The video code (~6k ported lines and an encoder) would double the size of `mbr-imagegen`. Image-only consumers would then compile and audit video code and the H.264 encoder, or face another layer of features.
  - The port core needs neither candle nor `mbr-imagegen`. So ThunderForge can build its job flow against `MemVideoGenerator` (SC-003) without pulling in any GPU code.
- **Alternatives considered**: a `video` feature of `mbr-imagegen` (rejected for the reasons above); a separate `mbr-gpu-local` crate for the shared GPU pieces (another crate for about 600 lines; R7 exposes them from `mbr-imagegen::local::parts` instead).

## R6. Error codes: a separate enum with the same codes

- **Decision**: `VideoError` (`#[non_exhaustive]`, `thiserror`) has the same variants as `GenerateError` that make sense for video: `Unreachable`, `Busy`, `OutOfMemory`, `Timeout`, `Cancelled`, `BadOutput`, `Protocol`, `Invalid`. It adds `InvalidFrames { requested, below, above }`, whose message names the nearest valid counts (US2-2). `code()` returns the same strings as `GenerateError::code()`, and a CPU test asserts the two tables match.
- **Rationale**:
  - `GenerateError`'s messages say "the image generator…", which would mislead in video logs.
  - FR-004 asks for the *codes* to match, so consumers handle both the same way. It doesn't ask for one type.
  - A shared type would also tie the video core to `mbr-imagegen`.
- **Alternative considered**: re-exporting `GenerateError` (wrong messages; couples the cores).

## R7. Sharing one GPU: `GpuLock` with exclusive residency

- **Decision**: Add to `mbr-imagegen::local` a cloneable `GpuLock`, which both local generators accept through their builders.
  - **Who may compute**: it is a one-permit semaphore. `try_acquire` maps to `Busy`; an optional `wait(Duration)` gives a bounded wait, which also ends in `Busy`.
  - **Who may stay loaded**: the `Residency` policy.
    - `Shared` (default): every generator keeps its models loaded. This suits GPUs with ≥ 40 GB.
    - `Exclusive`: when generator B takes the lock and A's models are still loaded, the lock first asks A to release them. A's worker drops its models and acknowledges, then B (re)loads its own.
  - Each generator gains `release()` (FR-016): it drops its models, and they reload lazily on the next request, inside that request's lock hold. The consumer's wiring is unchanged.
- **Rationale**: from measured numbers, both model sets can't stay loaded on 24 GB.
  - Z-Image's resident transformer is 12 GB and LTX's weights are 6.3 GB. With the desktop's 3 GB, that's 21.3 GB before any working memory.
  - LTX needs about 6.5 GB working memory at 768 × 512 × 97, and Z-Image about 3 GB at 1024².
  - `Exclusive` keeps SC-005 free of out-of-memory failures. The cost is a reload on each switch: about 10 s for images (the cold build measured 10.2 s) and about 6 s for video. The guide documents this.
- **`mbr-imagegen::local::parts`**: a new public module of the shared building blocks:
  - the safe safetensors loader and weight fingerprint;
  - device opening and the device-error mapping;
  - `TileLayout` and its blend weights;
  - seeded noise;
  - `GpuLock` itself.
  It is documented as a building block for sibling local generators, not as a stable end-user API.

## R8. Determinism

- **Decision**: Draw noise on the CPU from `ChaCha8Rng` seeded by the request seed, as 022 does; then upload. Image→video conditioning noise uses `seed + 1`. The scheduler is deterministic, and the encoder is deterministic for given bytes and settings: the probe's three runs gave identical sizes, and the crate gates releases on byte-identical output.
- **Rationale**: FR-010. SC-001's measurements show the CUDA kernels give the same bytes for the same inputs on the same machine (022's `same_seed_same_bytes` passed on this GPU).

## R9. Decode tiling in space and time

- **Decision**: Port `candle-video`'s VAE tiling: spatial tiles with blended overlap, plus temporal chunks of latent frames with a causal overlap.
  - Tiling is chosen by a pure layout function. At the default maximum (768 × 512 × 97) the layout is a single tile, because the spike decoded that whole within 15.8 GB.
  - Larger sizes allowed by configuration split into tiles.
  - Each tile checks for cancellation.
- **Rationale**: FR-011. The spike's untiled 1216 × 704 run peaked at 21 GB. Tiling keeps larger configured sizes inside the budget, and the single-tile default avoids paying seams and time where they aren't needed.
- **Also from the 0.9.8 preset**: decode with `decode_timestep = 0.05` and `decode_noise_scale = 0.025` (`configs.rs:233`).

## R10. What goes upstream

- **Decision**: Write `upstream-candle.md` proposing LTX-Video for `candle-transformers`. That means the ported modules, with per-token timesteps. The owner sends it if they choose. FR-020 asks for a write-up only; nothing in this spec waits on it.
- **Also**: a note to `rusty_h264` about the empty first output in constant-QP mode. It's a one-paragraph issue, sent by the owner if they choose.
