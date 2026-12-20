# Research: LTX quality tiers

The evidence behind these decisions is spike 025 (`specs/025-video-model-spike/ledger.md`) and its code on branch `025-spike-code`.

## R1. Where the tier lives

**Decision**: The tier is a core enum, `VideoTier { Draft, Preview, Final }`, marked `#[non_exhaustive]`. It appears in three places:
- `VideoRequest.tier: Option<VideoTier>`, an override; `None` means the generator's default;
- `GeneratedClip.tier: Option<VideoTier>` and `GeneratedClip.model: String`, the provenance;
- `VideoGeneratorInfo.tier: Option<VideoTier>`, the default.

An adapter without tiers reports `None` and ignores the override.

**Rationale**: The owner wants tiers set at build time and overridable per request (clarification). Callers, `Scene` and future adapters such as Wan or a cloud adapter speak in tiers, not model names, which keeps the core agnostic.

**Alternatives**:
- *A model-name string on the request*: leaks adapter detail into callers.
- *A separate generator per tier with no request field*: rejected by the owner's "both" answer.

## R2. One worker that switches models, or one worker per model

**Decision**: One worker per generator. It holds the T5 encoder and at most one variant's transformer and VAE.
- A job for another variant first releases the loaded device models (the existing `release()` path), then loads the other variant's.
- That happens inside the job, so inside the GPU lock and the busy flag.

**Rationale**:
- Two resident models can't fit: 16.4 GB plus 21.3 GB peaks.
- Release and reload already exist and are tested under `GpuLock` Exclusive.
- T5 (Q5_K_M, on the CPU) is shared, so a switch reloads only the device models: about 10 s for the 2B and 17 s for the 13B, measured.

**Alternatives**: Two workers sharing a `GpuLock` (what a caller can already do with two generators) duplicates the 4 GB T5 in RAM. Callers who want that can still build two generators.

## R3. Holding the 13B's fp8 weights

**Decision**: `mbr-imagegen`'s loader recognises `F8_E4M3`. A new `load_tensors_raw_fp8` keeps such tensors as `u8` with the stored bytes, and converts everything else to the requested dtype as today.

The transformer's `Linear` holds either a normal weight, or a `u8` weight plus a 256-entry bf16 lookup table. Its forward pass computes `table.index_select(bytes)`, reshapes, and multiplies as before.

**Rationale**:
- Candle 0.11.1 has `DType::F8E4M3`, but its CUDA cast looks up `cast_f8e4m3_bf16` while the PTX defines `cast_f8_e4m3_bf16`. The result is CUDA "named symbol not found" (spike 025).
- The table is exact: every F8E4M3FN byte has one bf16 value, and both have the same exponent range up to 448. It needs no fp8 hardware, so it works on Ampere and on CPU tests.
- Measured cost: 61 s per clip, with no out-of-memory once the tiles are smaller (R5).

**Alternatives**:
- *Patching candle*: a vendored fork is ruled out. Report the bug upstream instead, and drop the table once it's fixed.
- *Converting the whole file to bf16 at load*: 26 GB, which doesn't fit.
- *Quantising to GGUF Q8 locally*: more code, a second file format, and not byte-for-byte the official weights.

## R4. Which tensors are fp8

**Decision**: Read it from the file's header: every tensor whose stored dtype is `F8_E4M3`. The loaded map's dtype marks them (`u8`). `Transformer::new` takes the set of fp8 paths explicitly. The spike's global `Mutex` goes away.

**Rationale**: The official file has 480 such tensors: the 10 linear weights in each of 48 blocks. No scale tensors exist, so the stored value is the weight.

A file whose fp8 tensors aren't linear weights is refused with `BadWeights` naming the tensor.

## R5. Per-model decode tiling and limits

**Decision**: Each variant carries its decode tiling and its default limits.
- **2B:** today's `DecodeTiling::default()` (24, 4, 12, 8).
- **13B:** (12, 2, 4, 3), measured to fit.
- **Limits:** both default to `max_frames` 121 and `max_pixels` 768 × 512 for the 13B. That's measured; 1216 × 704 is pending chunk 3.

Builder settings still override the limits. A request over the limit of the tier that serves it is refused with the existing errors.

**Rationale**: The 13B's transformer stays resident during decode, so the decode has about 5 GB less room. The default 2B tiles ran out of memory on the 13B (spike 025).

## R6. What "preview" is

**Decision**: Preview is the 13B with fewer denoising steps at the same size and seed. It uses the existing sigma resampling (`resample`), which keeps the curve's ends.
- The step count is a constant, `PREVIEW_STEPS`, taken from spike 025's chunk 3.
- Chunk 3 measures 13B at 3 and 4 steps against 7.
- It also measures 13B at a smaller size (512 × 352), as the alternative, with SSIM of each preview against its final.
- Until then the plan assumes 4 steps, and the tasks keep that constant in one place.

**Rationale**:
- With the same seed, size and latent shape, the initial noise is identical, and the early steps fix the composition. So a run with fewer steps should predict its own final.
- A smaller size changes the latent shape, and with it the noise, so it is less likely to keep the shot.
- Either way, chunk 3's numbers go into the guide (FR-010).

**Alternatives**: Previewing with the 2B is already the draft tier (owner: "offer both").

## R7. Files and verification

**Decision**:
- The 13B's file is `ltxv-13b-0.9.8-distilled-fp8.safetensors`, in the same model directory as the 2B's, beside `text_encoder_gguf/`.
- `ModelFiles::locate` gains the variant, and the build checks only the default tier's file.
- A request whose tier needs a missing file fails with `VideoError::Refused("the 13B weights are not installed")`, which has the code `workflow_refused`. It never falls back.
- The fingerprint is per variant, as today (name, size and header), and is reported as the default variant's.

**Rationale**: One directory means one setting for callers, and the files share the text encoder. Checking at build time only the files the default tier needs keeps draft-only installs working. That's the spec's "only one model is downloaded" edge case.

## R8. Observability

**Decision**: The `videogen.generate` span gains `tier` and `model` fields. `videogen.local.load` gains `model` and `reason` (`first`, `reload` or `switch`). There are no new metrics.

**Rationale**: Switching models costs 10–17 s, so the reason should show in traces.
