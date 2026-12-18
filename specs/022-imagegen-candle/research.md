# Research: mbr-imagegen local GPU generator and tiled upscaler (022)

Evidence comes from the 2026-12-18 spikes on an RTX 3090 Ti (24 GB, ~3 GB used by the desktop). The spike code is outside the repository in `~/development/spikes/` (`candle` checkout at `e3e84bd` with examples `z_image`, `z_upscale`, `st_bf16`; `zout/matrix.sh`; results `zout/matrix-125527.csv`). It is the behaviour baseline, not code to copy wholesale.

## R1. Model and framework

- **Decision**: Z-Image-Turbo through candle 0.11.1 (`candle-core`, `candle-nn`, `candle-transformers` from crates.io). Text encoder, VAE and scheduler come from `candle_transformers::models::z_image` unchanged; the transformer's top-level `forward` is mirrored without masks (R4).
- **Rationale**: Measured 8.3 s (6 steps) / 10.9 s (9 steps) per 1024 picture with flash attention and bf16 weights, 19.1 GB peak including the desktop. Apache-2.0 model, not gated. candle is MIT OR Apache-2.0.
- **Alternatives**: FLUX.1 schnell on candle (Q8 GGUF): OOM at 1024, ~2× slower than ComfyUI fp8 at 768, needs T5 reloaded per prompt; rejected. `burn`, `tch` (libtorch, C++), `ort` (ONNX Runtime, C++): no Z-Image port, and the last two are not pure Rust.

## R2. Keeping `cargo test --workspace --all-features` working without CUDA

- **Decision**: CUDA and flash attention sit behind their own features (`local-cuda`, `local-flash-attn`). The Makefile's `test`, `lint` and `doc` targets run `--workspace --all-features --exclude mbr-imagegen` plus one `-p mbr-imagegen` invocation with the CPU-safe feature list (`comfyui,mem,testkit,local,upscale`). A new `test-gpu` target builds `local-flash-attn,upscale,mem,testkit` and runs the `#[ignore]` GPU tests.
- **Rationale**: Cargo has no way to exclude one feature from `--all-features`. CI has no CUDA toolkit and building the flash-attention kernels takes ~45 min and several GB of RAM. Every line of the crate except the CUDA kernels is still built, linted, documented and tested in CI, because candle compiles and runs on the CPU.
- **Alternatives**: A separate crate outside the workspace (loses shared lints, version and CI); selecting CUDA through the consumer's own candle feature unification (would switch CUDA on for every user of the workspace); a `--cfg` flag (hidden, not discoverable). Recorded in Complexity Tracking.

## R3. Loading weights without `unsafe`

- **Decision**: A crate-local safetensors reader: read the 8-byte header length and the JSON header, then read each tensor's byte range with `FileExt::read_exact_at`, build it with `Tensor::from_raw_buffer` on the target device, cast to bf16, and hand the map to `VarBuilder::from_tensors`. Host memory peaks at the largest single tensor (~100 MB).
- **Rationale**: The spike used `VarBuilder::from_mmaped_safetensors`, which is `unsafe`, and the constitution forbids `unsafe` in every crate. `candle::safetensors::load` is safe but reads a whole 5–9 GB shard into host RAM, which the owner's 32 GB machine cannot spare beside other work (MemAvailable was 9–14 GB throughout the spike).
- **Alternatives**: `VarBuilder::from_buffered_safetensors` (whole file in RAM); allowing `unsafe` for mmap (constitution change). Rejected.

## R4. The attention-mask shortcut

- **Decision** (revised during implementation): candle 0.11.1 makes every building block public (`ZImageTransformerBlock`, `FinalLayer`, `TimestepEmbedder`, `RopeEmbedder`, `patchify`, `unpatchify`, `create_coordinate_grid`), so `src/local/zimage.rs` rebuilds only the top-level model (~110 lines) from them, with the same tensor names, and passes no mask: the generator never pads a caption, so every mask would be all ones. Flash attention is candle's own, turned on through `candle-transformers/flash-attn` by `local-flash-attn`. The file carries `TODO(upstream): candle z_image mask skip` and is deleted once candle releases the fix. The originally planned vendoring of the whole ~1,090-line file is not needed.
- **Rationale**: candle's `ZImageTransformer2DModel::forward` builds all-ones masks internally and passes `Some(mask)` to every layer; its flash path falls back to plain attention whenever a mask is present. The fields are private, so it cannot be steered from outside. Measured effect: 1024 × 9 steps went from 22.2 s to 18.0 s (mask removed, plain attention) and to 10.9 s (flash attention).
- **Alternatives**: A git dependency on a patched candle fork (`deny.toml` has `allow-git = []`, and consumers pin by tag); waiting for upstream (blocks the feature). The upstream write-up is `upstream-candle.md`; sending it is the owner's decision.

## R5. Tokenizer

- **Decision**: `tokenizers` 0.23 with `default-features = false, features = ["fancy-regex"]`.
- **Rationale**: The default `onig` feature builds a C library; `fancy-regex` is pure Rust and is what candle's own examples enable. Qwen3's tokenizer is byte-level BPE and loads with it (as in the spike).

## R6. One generation at a time, on its own thread

- **Decision**: The generator owns one worker thread that owns the device and the models. `generate` and `upscale` take a non-blocking busy guard (an `AtomicBool` swapped in a drop guard); if it is taken they return `GenerateError::Busy` at once. Otherwise they send the job over a channel and await a oneshot reply. The worker checks the `CancellationToken` between denoising steps, between tiles, and before encoding the PNG.
- **Rationale**: candle calls block the thread for seconds; running them on a Tokio worker would stall the runtime. One owning thread keeps all CUDA state on one OS thread. Busy-not-queue is the spec's assumption.
- **Alternatives**: `spawn_blocking` per request (models must be `Send + Sync` and shared; device context moves between threads); an async mutex (queues silently, against the spec).

## R7. Deterministic noise

- **Decision**: Draw the initial noise on the CPU from `rand_chacha::ChaCha8Rng` seeded with the request's seed, then move it to the device. Upscale noise uses the same generator with the seed and stage index.
- **Rationale**: Device RNGs differ across backends and driver versions; CPU-drawn noise makes the same seed give the same picture on CPU and GPU builds, so a CPU unit test can pin the noise.

## R8. Tiled decode and tiled upscale

- **Decision**: Tile layout, blend weights (linear ramps over the overlap, normalised by the summed weights) and schedule slicing are plain functions over sizes, unit-tested on the CPU. Decode tiles: 64 latent px (512 image px) with 16 overlap for generation, 96/16 for upscale; refine tiles: 128 latent px (1024 image px) with 32 overlap. Upscale blends the tiles' velocity predictions before each scheduler step (MultiDiffusion), accumulates the decoded picture on the host, and resizes with Lanczos3 from the `image` crate.
- **Rationale**: Whole-image decode at 1024 ran out of memory; 512 px tiles decoded 1024 in 2.8 s with no visible seams. Blending predictions per step (not per finished tile) is what kept 25-tile 4K and 121-tile 8K outputs seamless.
- **Measured strengths** (9-step schedule, entry step → sigma): 6 → 0.335 smooths; 5 → 0.446 adds texture cleanly (default); 4 → 0.557 slight artefacts; 3 → 0.668 grows a duplicate head.

## R9. Text encoder memory

- **Decision**: `TextEncoderMode::PerRequest` (default) loads the Qwen3 encoder (~8 GB bf16), encodes, and drops it; `Resident` keeps it. Both use an LRU cache (workspace `lru`) of encodings keyed by SHA-256 of the description, default 32 entries, values kept on the device.
- **Rationale**: Transformer (11.5 GB) + encoder (~8 GB) + 1024 activations + 3 GB desktop exceeds 24 GB. Loading took ~5 s, encoding 0.15 s. Repeated descriptions (retries, variations by seed) skip both.

## R10. Out-of-memory handling

- **Decision**: Map a candle error whose CUDA driver code is `CUDA_ERROR_OUT_OF_MEMORY` to `GenerateError::OutOfMemory`; all per-request tensors live in the job's scope so they are dropped before the reply; then `device.synchronize()`.
- **Rationale**: cudarc's stream-ordered pool keeps freed blocks for reuse, so held memory plateaus at the largest request rather than leaking; SC-004 measures it. Explicit pool trimming is not exposed by candle 0.11.1 and is not needed for correctness.

## R11. Fingerprint

- **Decision**: SHA-256 over each weight file's name, size and safetensors header bytes, in path order.
- **Rationale**: Hashing 11.5–22.9 GB of tensor data would add ~20 s to every start. The header lists every tensor's name, dtype, shape and offsets, so it changes whenever the weights' layout or precision does; the size catches truncation.

## R12. bf16 converter

- **Decision**: A library function `convert_to_bf16(src_dir, dst_dir)` plus an example binary. It streams: writes the output header (offsets computed from shapes), then reads, casts (via `half`) and writes one tensor at a time on the CPU. No GPU needed.
- **Rationale**: The spike's converter used the GPU and `candle::safetensors::save`, which needs every tensor in memory at once. Streaming keeps host memory at one tensor and lets CI test it on a tiny fixture file.

## R13. MSRV

- **Decision**: Check in the first task that candle 0.11.1 and its dependencies build on the pinned 1.99.1; if not, record the needed version and raise it with the owner before continuing.
- **Rationale**: The spike built on 1.100.1; the workspace pins 1.99.1.
