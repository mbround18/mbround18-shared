# Feature Specification: mbr-imagegen local GPU generator and tiled upscaler

**Feature Branch**: `022-imagegen-candle`

**Created**: 2026-12-18

**Status**: Draft

**Input**: User description: "mbr-imagegen candle adapter: a pure-Rust, in-process ImageGenerator for Z-Image-Turbo on a local CUDA GPU, as a new opt-in feature of mbr-imagegen (no Python, no container, no ComfyUI). Grounded in the 2026-12-18 spike on an RTX 3090 Ti (24 GB, ~3 GB used by the desktop): candle 0.11.1 Z-Image with flash attention, bf16 weights, guidance off, tiled VAE decode: 1024px 6 steps 8.3 s / 9 steps 10.9 s, 1280px 6 steps 11.8 s, peak ~19 GB VRAM incl desktop; bf16 weights load in 8 s vs 19-21 s from the f32 originals; whole-image VAE decode OOMs at 1024 so decode is tiled (512 px tiles, blended overlap); candle's Z-Image passes an all-ones attention mask that disables flash attention, so the adapter must not pass a mask when nothing is padded; text encoder (Qwen3, ~8 GB) is freed after encoding or loaded per request to fit beside the transformer. The adapter implements the existing ImageGenerator port (describe/health/generate with CancellationToken, GenerateError codes incl OutOfMemory, Busy, Cancelled, Invalid), passes the existing testkit conformance suite, keeps models resident between requests, serialises GPU work (one generation at a time, Busy or queue), honours cancellation between denoising steps, validates sizes (multiple of 16, configured max), and loads weights from a local model directory (no network at runtime; downloading is out of scope). Steps configurable with default 9 (6 as a fast preset), guidance off by default. Also in scope as a separate, generator-agnostic step: tiled upscale-and-refine (generate at native size, Lanczos upscale, tiled encode, re-denoise the tail of the schedule over overlapping 1024 px latent tiles with blended predictions, tiled decode), measured at 4K in 2.1-2.6 min and 8K in 9.3 min at ~22 GB VRAM; refine strength configurable (sigma 0.446 best at 2K; 0.668 grows duplicate subjects), and a separate refine prompt so tiles need not repeat the subject. FLUX via candle is out of scope (spike: OOM at 1024, 2x slower than ComfyUI fp8). CI has no GPU: GPU tests are ignored by default and run by hand; CPU-only build and unit tests (tiling maths, blending weights, schedule slicing, size validation) must run in CI. Upstream candle patches (mask skip) should be proposed to candle and carried as a minimal local wrapper until released."

## Context

`mbr-imagegen` (spec 019, v0.3.0) gives our projects one port for "one picture for this description at this size", a ComfyUI adapter and an in-memory fake. ComfyUI means a Python install or a container beside the consuming program, its own model files and its own process to keep alive. ThunderForgeVTT's local worker runs exactly that today.

On 2026-12-18 the owner asked whether image generation could run in-process, in pure Rust, on their own GPU. Two spikes on an RTX 3090 Ti (24 GB, with about 3 GB taken by the desktop) answered it:

- **FLUX.1 schnell through the Rust ML framework** ran out of memory at 1024 × 1024 and was about twice as slow as ComfyUI's fp8 build at 768 × 768. It is not worth an adapter today.
- **Z-Image-Turbo through the same framework** works well once four things are done: attention is fused, the weights are stored at half precision, the picture is decoded in tiles, and a needless attention mask is dropped. Measured per picture, models already loaded:

  | Size | 6 steps | 9 steps | Peak GPU memory (incl. desktop) |
  |---|---|---|---|
  | 512 | 2.1 s | 3.0 s | 19.1 GB |
  | 768 | 4.7 s | 6.6 s | 19.1 GB |
  | 1024 | 8.3 s | 10.9 s | 19.1 GB |
  | 1280 | 11.8 s | 18.0 s | 19.1 GB |

  Loading takes 8 s from half-precision weights against 19–21 s from the published full-precision files. ComfyUI's FLUX fp8 made a 1024 picture in 5.5 s, so the local generator is within a factor of two of it, needs nothing but the program and the model files, and the pictures are of comparable quality.

- **Tiled upscale-and-refine** took a 1024 picture to 4096 × 4096 in 2.1–2.6 minutes and to 8192 × 8192 in 9.3 minutes, never above about 22 GB of GPU memory. The refine strength matters: a light refine only smooths, a medium one adds real texture, and a strong one grows duplicate subjects inside tiles because every tile is told the whole scene's description.

This spec turns those results into two opt-in pieces of `mbr-imagegen`: a local GPU generator behind the existing port, and an upscaler that takes any picture (from any generator) to a larger size. The spike code lives outside the repository (`~/development/spikes/`) and is the behaviour baseline.

## User Scenarios & Testing *(mandatory)*

The "user" is a developer on a consuming project (ThunderForge's local worker first), and the person whose machine has the GPU.

### User Story 1 - Generate pictures in-process on a local GPU (Priority: P1)

A developer builds the local generator from a model directory on disk and a few settings (steps, largest allowed size). They use it through the same port as the ComfyUI adapter: describe, check health, and generate one picture per request with a description, a size, an optional seed, a run label and a byte cap. No other process, container or network connection is needed. The models load once and stay ready, so every request after the first only pays for the picture itself.

**Why this priority**: It is the feature the owner asked for: image generation with no Python, no container and no ComfyUI. On its own it lets ThunderForge's worker drop its ComfyUI dependency on machines that have a suitable GPU.

**Independent Test**: On a machine with a suitable GPU and the model directory, build the generator, run the shared conformance suite against it, then generate pictures at 512, 768, 1024 and 1280 and check their sizes, timings and that two requests with the same seed and settings give the same picture.

**Acceptance Scenarios**:

1. **Given** a model directory with every required file, **When** the generator is built, **Then** it loads without any network access and reports its adapter name and a model label in its description.
2. **Given** a built generator, **When** a 1024 × 1024 picture is requested with 6 steps, **Then** a PNG of exactly that size is returned within the byte cap and the result reports the seed used.
3. **Given** the same description, size, steps and seed, **When** two pictures are requested, **Then** they are identical.
4. **Given** a request for a size that is not a multiple of 16, or larger than the configured maximum, **When** it is submitted, **Then** it fails at once with an invalid-request error and no GPU work starts.
5. **Given** a picture in progress, **When** the caller cancels, **Then** the call returns `cancelled` before the next denoising step completes and the generator is ready for the next request.
6. **Given** a picture in progress, **When** a second request arrives, **Then** the second request is refused as busy and the first is unaffected.
7. **Given** a missing or incomplete model directory, **When** the generator is built, **Then** building fails with an error naming which part is missing (never the directory's full path) and nothing is left loaded.

---

### User Story 2 - Fail clearly when the GPU runs out of memory (Priority: P1)

The person's GPU is shared with their desktop and other programs. When a request needs more memory than is free, the developer gets the existing out-of-memory error code, the generator stays usable for smaller requests, and the GPU memory it held is not leaked.

**Why this priority**: On a 24 GB card the generator runs within a few gigabytes of the limit. A memory failure that wedges the generator or the GPU would make it unusable as a service.

**Independent Test**: On the GPU machine, request a size known to exceed free memory (or reserve memory first with a second process), check the error code, then request a 768 picture and check it succeeds.

**Acceptance Scenarios**:

1. **Given** too little free GPU memory for a request, **When** it runs, **Then** it fails with `out_of_memory` and the next smaller request succeeds.
2. **Given** a generator that has served 50 requests at mixed sizes, **When** its GPU memory is measured between requests, **Then** it has not grown beyond what the first request at the largest size needed.

---

### User Story 3 - Upscale any picture to 4K or 8K with added detail (Priority: P2)

A developer has a picture from any generator (local, ComfyUI or a file) and wants it larger: 2K, 4K or 8K. They hand it to the upscaler with a target size, a refine strength and, optionally, a refine description used for the tiles instead of the whole-scene description. The upscaler enlarges the picture in stages, re-renders it tile by tile with the local model so fine detail is added, and returns the larger picture. GPU memory stays at the level of a single 1024 picture whatever the output size.

**Why this priority**: The owner wants to see how far detail can go, and large pictures (maps, posters, prints) are a real use. It depends on the local model from Story 1, so it comes second.

**Independent Test**: On the GPU machine, upscale the 1024 reference picture to 2048 and 4096 at the default strength, check the sizes and timings, and inspect crops at the tile boundaries for visible seams and inside the subject for duplicated features.

**Acceptance Scenarios**:

1. **Given** a 1024 picture, **When** it is upscaled to 4096 at the default strength, **Then** a 4096 × 4096 PNG is returned with no visible seams at tile boundaries and no duplicated subject.
2. **Given** any target size up to 8192, **When** the upscale runs, **Then** peak GPU memory stays within the same budget as generating one 1024 picture plus a fixed margin.
3. **Given** a refine description that leaves out the subject, **When** a stronger refine is used, **Then** tiles add texture without growing new copies of the subject.
4. **Given** an upscale in progress, **When** the caller cancels, **Then** it returns `cancelled` before the next tile completes.
5. **Given** a target size that is smaller than the input, not a multiple of 16, or above the configured maximum, **When** it is submitted, **Then** it fails at once with an invalid-request error.

---

### User Story 4 - Build and test without a GPU (Priority: P2)

A developer without a GPU, and CI, can build the crate with the new features on and run every test that does not need a GPU: size validation, tile layout, blending weights, schedule slicing and the error mapping. GPU tests exist but are skipped unless asked for.

**Why this priority**: CI has no GPU, and the repository requires deterministic offline tests (Constitution IV). Without this the feature could only be checked by hand.

**Independent Test**: In CI, build with the new features and run the test suite; every GPU-free test runs and passes, and the GPU tests are reported as skipped.

**Acceptance Scenarios**:

1. **Given** a machine without a GPU or GPU toolkit, **When** the crate is built and tested with the new CPU-safe features, **Then** the build succeeds and every non-GPU test passes.
2. **Given** a tile layout request for any image size from 512 to 8192 and any tile and overlap setting, **When** tiles are computed, **Then** they cover every pixel, stay inside the image, and their blend weights sum to one at every pixel.

### Edge Cases

- A description that encodes to more text than the model accepts: it is truncated to the model's limit and the result is still produced; the truncation is reported in a tracing event, never with the description's text.
- A description with padding (batching several descriptions) needs the attention mask: the mask is passed only when some position is padding, and the result is the same as without the shortcut.
- Non-square sizes (e.g. 1280 × 768): accepted when both sides are multiples of 16 and within the maximum.
- The model directory changes on disk while the generator is running: the loaded models are unaffected; nothing is re-read until the generator is rebuilt.
- The GPU disappears or the driver resets mid-run: the call fails with an unreachable error and health reports down until the generator is rebuilt.
- Cancellation during model loading: building is not cancellable mid-load, but it does not start if the token is already cancelled.
- The byte cap is smaller than the encoded picture: the call fails with `bad_output` and returns no bytes, as for every adapter.
- An upscale input that is not square, or whose aspect does not match the target: the target keeps the input's aspect ratio; a target that would distort it is refused.
- Two generators built in one process on one GPU: allowed, but the developer is warned in the guide that each holds its own copy of the models.

## Requirements *(mandatory)*

### Functional Requirements

**Local generator**

- **FR-001**: The crate MUST offer a local GPU generator behind a new opt-in feature, off by default, that implements the existing image-generation port without changing it.
- **FR-002**: The generator MUST load every model it needs from a local directory given by the developer and MUST NOT open any network connection, at build time or at run time.
- **FR-003**: The generator MUST accept the published model files and a half-precision copy of the transformer, and SHOULD load the half-precision copy when present.
- **FR-004**: The crate MUST provide a way to produce the half-precision copy from the published files without needing host memory larger than one weight file.
- **FR-005**: The generator MUST keep its image models loaded between requests, so a request pays only for its own picture.
- **FR-006**: The generator MUST support a text-encoder mode setting: keep it loaded, or load it per request and free it after encoding. The default MUST fit a 24 GB GPU that already has 3 GB in use. It MUST cache encodings of recent descriptions so a repeated description skips the encoder.
- **FR-007**: The generator MUST run at most one generation at a time on its GPU and MUST refuse a concurrent request with the busy error rather than risk running out of memory.
- **FR-008**: The generator MUST validate width and height (multiples of 16, between 256 and a configured maximum, default 1280) before any GPU work, and refuse invalid sizes with the invalid-request error.
- **FR-009**: The number of denoising steps MUST be configurable (default 9, with 6 documented as the fast preset); guidance MUST be off by default.
- **FR-010**: The same description, size, steps and seed MUST produce the same picture on the same machine and software versions; a request without a seed MUST get a generated one, reported in the result.
- **FR-011**: Generation MUST check for cancellation at least between denoising steps and between decode tiles, and return the cancelled error without finishing the picture.
- **FR-012**: The picture MUST be decoded in tiles with blended overlaps, so that decoding never needs more memory than one tile, and blending MUST leave no visible seams.
- **FR-013**: When no position in the description is padding, the generator MUST use the fused attention path; when padding exists it MUST pass the mask. Both paths MUST produce the same picture within normal numerical tolerance.
- **FR-014**: A GPU out-of-memory failure MUST map to the existing `out_of_memory` code, release the memory the request took, and leave the generator usable.
- **FR-015**: Health MUST report up when the GPU is reachable and the models are loaded, and down with the unreachable code otherwise, without running a generation.
- **FR-016**: The generator's description MUST name the adapter, a model label and a fingerprint of the loaded weight files, so results can be traced to the exact model.

**Upscaler**

- **FR-017**: The crate MUST offer an upscaler that takes any input picture, a target size and settings, and returns a larger picture, behind its own opt-in feature that builds on the local generator's.
- **FR-018**: The upscaler MUST enlarge in stages of at most 2× per stage, re-rendering each stage tile by tile with overlapping tiles whose predictions are blended before each step, so every tile sees one shared image.
- **FR-019**: Refine strength MUST be a setting, defaulting to the medium strength measured as best in the spike, with the documented risk that higher strengths can duplicate the subject.
- **FR-020**: The upscaler MUST accept an optional refine description used for every tile instead of the original description.
- **FR-021**: The upscaler's peak GPU memory MUST NOT grow with the output size; host memory MAY grow with it, bounded by the size of the output picture plus a fixed amount.
- **FR-022**: The upscaler MUST validate the target (larger than the input, multiples of 16, keeps the input's aspect ratio, within a configured maximum, default 8192) before any GPU work.
- **FR-023**: The upscaler MUST honour cancellation between tiles and report progress through tracing events (stage, tile index, tile count).

**Common**

- **FR-024**: The local generator MUST pass the crate's existing conformance suite on a GPU machine.
- **FR-025**: Every GPU-free piece (size validation, tile layout, blend weights, schedule slicing, error mapping, the half-precision converter's file handling) MUST be tested without a GPU in CI, deterministically.
- **FR-026**: GPU tests MUST be skipped by default and runnable by hand with one documented command.
- **FR-027**: Errors and tracing events MUST NOT contain the description, the refine description or the model directory's full path.
- **FR-028**: Any change needed in the upstream ML framework (the attention-mask shortcut, or anything else found) MUST be carried as the smallest local workaround, marked for removal, and written up as an upstream proposal for the owner to send.
- **FR-029**: The guide MUST document the supported GPU class and memory budget, the model files to fetch and where from (the crate does not download them), the half-precision conversion, the presets, and the measured timings.

### Key Entities

- **Local generator settings**: model directory, steps, largest size, text-encoder mode, description-cache size, device index.
- **Model directory**: tokenizer, text encoder, transformer (published or half-precision), image decoder, their configs; fingerprinted on load.
- **Upscale request**: input picture, target size, refine strength, optional refine description, seed, byte cap.
- **Tile layout**: tile positions over an image, tile size, overlap and per-pixel blend weights.
- **Refine schedule**: the full denoising schedule and the step it is entered at for a given strength.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On an RTX 3090 Ti with 3 GB already in use, a 1024 × 1024 picture at 6 steps takes at most 10 s and at 9 steps at most 13 s with models loaded, and peak GPU memory stays under 21 GB in total.
- **SC-002**: From a cold start with the half-precision copy, the generator is ready to serve in under 20 s on the same machine.
- **SC-003**: The local generator passes every test in the existing conformance suite, and ThunderForge's worker can switch to it by changing only its construction code and feature list.
- **SC-004**: 50 consecutive mixed-size requests complete with no failure and no growth in held GPU memory beyond the first largest request's.
- **SC-005**: A 1024 picture upscales to 4096 × 4096 in under 4 minutes and to 8192 × 8192 in under 15 minutes on the same machine, with peak GPU memory under 23 GB, and a reviewer finds no visible seams in crops across tile boundaries.
- **SC-006**: Cancellation returns within one denoising step (or one tile) of the signal in 10 of 10 trials.
- **SC-007**: CI builds the new features and runs every GPU-free test on a machine without a GPU, with the same result on 10 consecutive runs.
- **SC-008**: A marker description and a marker directory path planted in every error path appear in no error message, `Debug` output or tracing event.
- **SC-009**: No new licence, ban or advisory exceptions are needed in the repository's dependency policy, beyond any the owner approves explicitly for the GPU toolchain.

## Assumptions

- **Model.** Z-Image-Turbo (Apache-2.0, not gated) is the only model in scope. FLUX through the same framework is out of scope on the spike's evidence. Other models are later work behind the same feature.
- **GPU.** NVIDIA GPUs with at least 24 GB and compute capability 8.0 or newer are the supported class; others may work but are not tested. CPU generation is not supported (minutes per picture).
- **Busy, not queue.** Concurrent requests are refused as busy, matching the existing error code and leaving queueing to the consumer, who knows its own priorities. A bounded wait can be added later without breaking callers.
- **Text encoder default.** Per-request loading with a description cache is the default on 24 GB (loading takes about 5 s; encoding 0.15 s). Keeping it loaded is the option for larger GPUs.
- **Fused attention build.** The fused-attention kernels take about 45 minutes and several GB of RAM to compile once; this is accepted for the GPU feature and documented, with a cache directory so rebuilds are quick. CI does not build the GPU kernels.
- **Upstream changes.** Sending the upstream proposal is the owner's decision; this spec only requires writing it.
- **Model files.** Fetching the models is the consumer's job (or the person's, following the guide); the crate never downloads.
- **Pictures are PNG.** As in spec 019; other formats are later work.
- **Release.** Ships in the release after v0.3.0 as additions to `mbr-imagegen`; no existing behaviour changes.
