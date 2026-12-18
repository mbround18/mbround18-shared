# Feature Specification: mbr-videogen, local video generation alongside imagegen

**Feature Branch**: `023-videogen-ltx`

**Created**: 2026-12-18

**Status**: Draft

**Input**: User description: "A follow-up spec where we have videogen alongside imagegen, so ThunderForge could get video generation in the future. Use a native video diffusion model rather than frame-by-frame image generation: LTX-Video (Lightricks) through the Rust `candle-video` project (FerrisMind), 0.9.8 2B distilled, which denoises a whole block of frames in one pass with a 3D VAE and fits a 24 GB GPU." Owner decisions on 2026-12-18: cover both image→video and prompt→video; target LTX-Video 0.9.8 2B distilled under the LTXV Open Weights License.

## Context

Spec 019 gave our projects an image-generation port and spec 022 adds an in-process generator on the person's own GPU. ThunderForgeVTT wants video next: animate a scene, a portrait or a map that was generated or uploaded, and make short clips from a description.

Generating a video one frame at a time with an image model costs a full model pass per frame and flickers, because nothing ties one frame to the next. Video diffusion models generate a whole clip in one pass over a block of frames, so motion is coherent and the cost is shared.

Research on 2026-12-18 (verified, not taken from the pasted summary alone):

- **LTX-Video** (Lightricks) 0.9.8 2B distilled runs in 7–10 steps, makes up to 97 frames (about 4 s at 24 fps) at 768 × 512, and needs about 8–12 GB of GPU memory with tiling. Upstream supports conditioning on an image as well as a description.
- **`candle-video`** (FerrisMind, Apache-2.0, 30 stars, last change 2026-10-06) ports LTX-Video (prompt→video only) and Stable Video Diffusion to the same Rust ML framework as spec 022. It is not on crates.io and depends on a git fork of the framework, which this repository's dependency policy forbids. It is a reference to learn from and port from, not a dependency.
- **Licence**: LTX-Video 0.9.8 is under the *LTXV Open Weights License 0.X*. Free for any purpose except that organisations with at least $10M annual revenue need a paid licence. Its use-based restrictions (Attachment A) must be passed on as enforceable terms to anyone who uses the model through a product. The owner accepted these terms on 2026-12-18.

## Clarifications

### Session 2026-12-18

- Q: Image→video, prompt→video, or both? → A: Both (owner, 2026-12-18).
- Q: Which model? → A: LTX-Video 0.9.8 2B distilled, accepting the LTXV Open Weights License (owner, 2026-12-18).

## User Scenarios & Testing *(mandatory)*

The "user" is a developer on a consuming project (ThunderForge's local worker first), the person whose machine has the GPU, and the people who watch the result in ThunderForge.

### User Story 1 - Animate an existing picture (Priority: P1)

A developer has a picture: one made by the image generator, or one a game master uploaded. They ask the video generator to animate it with a short description of the motion ("the stag lifts its head, mist drifting"), a length and a frame rate. They get back a short clip whose first frame is the picture, plus the seed used. The clip plays in a browser.

**Why this priority**: It builds directly on what ThunderForge already makes (pictures) and gives game masters living scenes and portraits. The picture fixes the look, so results are more predictable than video from a description alone.

**Independent Test**: On a GPU machine with the model, animate the 1024 reference picture from spec 022 (resized to a supported size) into a 4-second clip; check that the first frame matches the input closely, that the clip plays in a browser, and the timings and memory against the success criteria.

**Acceptance Scenarios**:

1. **Given** a picture and a motion description, **When** a 97-frame clip at 24 fps is requested at 768 × 512, **Then** a browser-playable clip of 97 frames is returned whose first frame matches the picture (after resizing) and the result reports the seed.
2. **Given** a picture whose aspect differs from every supported size, **When** a clip is requested, **Then** the picture is centre-cropped and resized to the nearest supported size, and the result reports the size used.
3. **Given** the same picture, description, length and seed, **When** two clips are requested, **Then** they are identical.
4. **Given** a clip in progress, **When** the caller cancels, **Then** the call returns `cancelled` before the next denoising step completes.

---

### User Story 2 - Make a clip from a description (Priority: P1)

A developer asks for a clip from a description alone, with a length, a frame rate and a size. They get back a browser-playable clip and the seed.

**Why this priority**: It is what the Rust reference port already does, so it is the lowest-risk path and proves the whole pipeline (text encoding, denoising a block of frames, decoding, encoding the clip).

**Independent Test**: Generate a 4-second 768 × 512 clip from a reference description; check frame count, playback, timing and memory.

**Acceptance Scenarios**:

1. **Given** a description, **When** a 97-frame clip at 768 × 512 is requested, **Then** a browser-playable clip of that length and size is returned.
2. **Given** a frame count that the model cannot produce (it needs 8n + 1 frames), **When** it is requested, **Then** it fails at once with an invalid-request error that names the nearest valid counts.

---

### User Story 3 - The same port shape as images, and a fake for tests (Priority: P1)

A developer programs against a video port shaped like the image port: describe the generator, check health, generate one clip with stable error codes and cancellation. In tests they use an in-memory video generator that returns a fixed tiny clip and can be told to be slow, to fail, to run out of memory or to be unreachable.

**Why this priority**: ThunderForge's job flow for images (claim a job, generate, upload, report errors by code) should carry over to video with no new error handling. The fake lets ThunderForge build that flow before any GPU work lands.

**Independent Test**: Run a shared video conformance suite against the in-memory generator with no GPU.

**Acceptance Scenarios**:

1. **Given** the in-memory video generator, **When** a clip is requested, **Then** the same fixed clip bytes come back every time with the right content type.
2. **Given** each failure switch, **When** a clip (or health) is requested, **Then** the matching stable error code is returned, using the same codes as images.
3. **Given** a byte cap smaller than the clip, **Then** the call fails with `bad_output` and returns no bytes.

---

### User Story 4 - Share the GPU with image generation (Priority: P2)

On one machine, ThunderForge's worker may run both the image generator and the video generator. They must not run out of memory by working at the same time.

**Why this priority**: A 24 GB card cannot hold Z-Image (about 16 GB in use) and LTX-Video (8–12 GB) working at once.

**Independent Test**: Build both generators in one process with a shared GPU budget; start an image and a video request together; check that one runs and the other waits or is refused per configuration, and that neither runs out of memory.

**Acceptance Scenarios**:

1. **Given** both generators sharing one GPU, **When** requests overlap, **Then** at most one runs on the GPU at a time and the other gets `busy` (or waits, if the consumer chose waiting).
2. **Given** a generator that is idle, **When** the other needs the memory, **Then** the consumer can release the idle generator's models and rebuild it later, and the guide documents the load times.

### Edge Cases

- A description longer than the text encoder's limit: truncated, with a tracing event that does not contain the text.
- Image→video input that is not a picture, or is tiny (under 256 px on the short side): refused with `bad_output` or invalid-request, before GPU work.
- A requested frame rate other than the model's native 24 (e.g. 12 or 30): the clip is produced at 24 fps of model time and re-timed by the encoder, and the result reports the effective frame rate. Frame interpolation is out of scope.
- A clip that encodes larger than the byte cap: `bad_output`, no bytes.
- Lengths beyond what fits in memory on the device (e.g. 257 frames at 768 × 512 on 24 GB): `out_of_memory`, and the generator stays usable.
- The person's use of the model breaks the licence's use-based restrictions: this library cannot detect that; the guide and the generator's description carry the licence name so the consuming product can show the terms.

## Requirements *(mandatory)*

### Functional Requirements

**Port and fake**

- **FR-001**: The shared catalogue MUST offer a video-generation port shaped like the image port: describe, health, and generate one clip from a request with a cancellation signal, returning the clip or an error with a stable code.
- **FR-002**: A video request MUST carry a description, an optional negative description, an optional input picture (for image→video), width, height, frame count, frame rate, an optional seed, a run label and a byte cap.
- **FR-003**: A generated clip MUST carry the encoded bytes, a content type, the frame count, the effective frame rate, the size and the seed used.
- **FR-004**: The video port MUST reuse the image port's error codes (`generator_unreachable`, `out_of_memory`, `bad_output`, `cancelled`, `timeout`, `other`) so consumers handle both the same way.
- **FR-005**: The catalogue MUST ship an in-memory video generator with fixed output and failure switches, and a conformance suite any video adapter can run.

**Local LTX-Video generator**

- **FR-006**: A local video generator MUST run LTX-Video 0.9.8 2B distilled in-process on a local GPU, loading every model from a local directory with no network access, behind opt-in features (none on by default).
- **FR-007**: It MUST support prompt→video and image→video (conditioning the first frame on the input picture).
- **FR-008**: It MUST validate size (multiples of 32 within a configured maximum, default 768 × 512 and its transpose and 512 × 512), frame count (8n + 1, from 9 to a configured maximum, default 97) and frame rate before any GPU work.
- **FR-009**: It MUST keep its models loaded between requests, run one clip at a time, refuse a concurrent request as busy, and check for cancellation between denoising steps and decode tiles.
- **FR-010**: The same request and seed MUST produce the same clip on the same machine and software versions.
- **FR-011**: Decoding MUST be tiled in space and time so memory stays within budget at the default maximum size and length.
- **FR-012**: The clip MUST be encoded in a format that current browsers play natively, without native (C or C++) libraries in the build.
- **FR-013**: The generator's description MUST name the model and its licence ("LTXV Open Weights License 0.X") and fingerprint the loaded weights, so a consuming product can show the terms and trace results.
- **FR-014**: GPU out-of-memory MUST map to `out_of_memory` and leave the generator usable.

**Sharing the GPU**

- **FR-015**: The image and video local generators MUST be able to share one GPU through a common lock, so at most one of them computes at a time; the waiting side gets `busy` unless the consumer configured a bounded wait.
- **FR-016**: Each local generator MUST offer a way to release its models and reload them later without rebuilding the consumer's wiring.

**Quality gates**

- **FR-017**: Every GPU-free piece (validation, frame-count rules, cropping and resizing of input pictures, tile layout in space and time, clip encoding of a few synthetic frames, error mapping) MUST be tested without a GPU in CI, deterministically.
- **FR-018**: GPU tests MUST be skipped by default and runnable by hand with one documented command, sharing spec 022's GPU test setup.
- **FR-019**: Errors and tracing events MUST NOT contain descriptions or full paths.
- **FR-020**: Code learned from `candle-video` MUST keep its Apache-2.0 notice, and any change needed in the upstream ML framework MUST be carried as the smallest local workaround and written up for the owner to send upstream.
- **FR-021**: The guide MUST state the model licence, its revenue threshold and that its use restrictions must be passed on to users, alongside the supported GPUs, model files, features and measured timings.

### Key Entities

- **Video request**: description, negative description, optional input picture, width, height, frame count, frame rate, seed, run label, byte cap.
- **Generated clip**: bytes, content type, frame count, effective frame rate, width, height, seed used.
- **Video generator info**: adapter name, model label, licence name, weights fingerprint.
- **GPU lock**: shared by local generators on one device; held for the duration of one request.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On an RTX 3090 Ti with 3 GB already in use, a 97-frame 768 × 512 clip from a description is ready in under 60 s with the models loaded, and peak GPU memory stays under 20 GB in total. *(Targets to be confirmed by the planning spike; adjust before tasks if the spike shows otherwise.)*
- **SC-002**: An image→video clip of the same size and length meets the same bounds, and its first frame differs from the resized input by less than a small, documented per-pixel error.
- **SC-003**: ThunderForge can add video jobs to its worker by reusing its image job flow, with error handling unchanged (the same codes), proven against the in-memory video generator.
- **SC-004**: The clip plays in the current Chrome, Firefox and Safari releases without plugins.
- **SC-005**: With both local generators sharing one GPU, 20 interleaved image and video requests complete or are refused as busy, with no out-of-memory failure.
- **SC-006**: CI builds the new features (minus GPU kernels) and runs every GPU-free test with the same result on 10 consecutive runs.
- **SC-007**: A marker description and marker path planted in every error path appear in no error message, `Debug` output or tracing event.
- **SC-008**: No new licence, ban or advisory exceptions are needed for code dependencies; the model's own licence is documented, not a code dependency.

## Assumptions

- **Depends on spec 022.** The local GPU machinery (safe weight loading, the worker thread, tiling, CPU builds in CI, the GPU test target) comes from 022 and is reused, not rebuilt.
- **Crate boundary.** Video gets its own port and crate (`mbr-videogen`), because its request, result and output format differ from images. It depends on `mbr-imagegen` for the shared error codes and local GPU pieces. The plan records why this is not a feature of `mbr-imagegen`.
- **Reference port.** `candle-video` is read and ported from (Apache-2.0, notice kept), not depended on; its framework fork is replaced by the released framework plus any minimal local workaround.
- **Text encoder.** LTX-Video uses a large text encoder (T5-XXL). It is loaded per request or kept in a quantised form, as the plan's spike shows best; it must fit the same 24 GB budget.
- **Output format.** A browser-native format encoded in pure Rust is required; the plan chooses which (for example AV1 in WebM). Individual frames are available to the consumer as well.
- **Frame rate.** The model's native rate is 24 fps; other rates are re-timed, not interpolated. Frame interpolation (e.g. RIFE) is out of scope.
- **Other models.** Wan 2.x (Apache-2.0) and Stable Video Diffusion are later adapters behind new features; the port must not assume anything LTX-specific beyond the 8n + 1 frame rule, which lives in the adapter.
- **Licence.** The owner accepted the LTXV Open Weights License on 2026-12-18 for their use. Passing its use restrictions on to ThunderForge's users is ThunderForge's job; this spec only documents it.
- **Release.** After spec 022 ships.
