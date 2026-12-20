# Feature Specification: LTX quality tiers (fast 2B previews, 13B final renders)

**Feature Branch**: `026-ltx-quality-tiers`

**Created**: 2026-12-19

**Status**: Draft

**Input**: Owner direction during spike 025 (2026-12-19), after watching the 2B and 13B clips: the 13B's hands are "leagues better", and "keeping both models on hand tho we could dual purpose allow previews in the light model and final render in the heavy weight model i think would be very valuable for a render pipeline". Also: "being able to pick and choose could be huge". Owner request: "draft the LTX quality tiers spec while we wait".

## Context

The shipped local video adapter (spec 023) runs one model: LTX-Video 0.9.8 2B distilled. Spike 025 showed that the 13B distilled model from the same family runs on the same machine (24 GB card, 32 GB RAM) through the same code, with a different model size and fp8 weights converted layer by layer. The results are in `specs/025-video-model-spike/ledger.md`.

| At 768 × 512, 121 frames (5 s) | 2B (shipped) | 13B |
|---|---|---|
| Render time per clip, model loaded | 27 s | 61 s |
| Peak card memory (including 1.7 GB of desktop) | 16.4 GB | 21.3 GB |
| Peak RAM | 7.2 GB | 7.2 GB |
| Owner's verdict on hands | weak | "leagues better" |

A still image followed by a 13B clip, both under the shared GPU lock, also worked (74 s for the switch and the clip).

The two models share the text encoder, the picture decoder and the sampling schedule. What differs is the transformer's size, how its weights are stored (bf16 versus fp8), and how much memory decoding needs.

**Text-to-video previews don't predict the final shot.** With the same seed and prompt, the 2B and the 13B frame a text-to-video shot differently. Two things do keep a preview faithful:
- image-to-video from a shared still, which fixes the composition;
- previewing with the 13B itself at lower cost.

Spike 025's last GPU chunk measures how well the second holds, so this spec leaves the choice of preview mode to that result.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Render with the higher-quality model (Priority: P1)

A developer using the crate wants final renders from the 13B model. They point the local generator at the 13B files, choose the final tier, and render clips exactly as they do with the 2B today: same request, same result type, same errors.

**Why this priority**: The 13B is the reason for this spec: it fixes the weaknesses the owner saw (hands, eyelids, object permanence). Without it there is no tier to choose.

**Independent Test**: Build a generator for the 13B on the GPU machine, render one 121-frame clip at 768 × 512, and check:
- the clip has 121 frames;
- the generator reports the 13B as its model;
- the run stays within the card.

**Acceptance Scenarios**:

1. **Given** the 13B files are present and verified, **When** a developer builds the generator for the final tier and asks for a 5 s clip at 768 × 512, **Then** they get a 121-frame clip, and the generator describes itself as the 13B model, with that file's fingerprint.
2. **Given** a 24 GB card with about 1.7 GB used by the desktop, **When** the 13B renders at its default settings, **Then** it does not run out of memory. Its decode settings are chosen for the model, not borrowed from the 2B.
3. **Given** the 13B files are missing or don't match the official file, **When** the generator is built, **Then** building fails with an error naming the missing or mismatched file. A different model is never silently used instead.

---

### User Story 2 - Previews in the light model, finals in the heavy one, on one card (Priority: P1)

A render pipeline keeps both models available. It makes quick previews with the 2B, and the final render of the chosen take with the 13B. Pictures from the image model can come into the same flow. Everything shares one 24 GB card without the caller managing memory.

**Why this priority**: This is the owner's stated pipeline. Choosing a model per job only helps if both can live in one program without running out of memory.

**Independent Test**: In one program, build a 2B generator, a 13B generator and the image generator on one shared GPU lock. Alternate preview, still, final, preview. Every job should succeed, and no two should hold the card at once.

**Acceptance Scenarios**:

1. **Given** a 2B generator and a 13B generator on the same GPU lock, **When** jobs alternate between them, **Then** each job completes. Only one model holds the card at a time, and a released model reloads when it's next needed.
2. **Given** a still made by the image model, **When** the 2B and then the 13B animate that same still with the same prompt and seed, **Then** both clips start from that still, so the preview's composition matches the final's.
3. **Given** a caller cancels a preview, **When** a final render is queued behind it, **Then** the final starts once the preview has released the card, as cancellation works today.

---

### User Story 3 - Pick a tier without knowing the model internals (Priority: P2)

A developer, or a tool built on the crate, wants to say "preview" or "final" rather than knowing model sizes, file names or decode settings. They also want to be able to name a specific model when that matters, for example in a test.

**Why this priority**: It makes the pipeline easy to use and keeps future models (a Wan adapter, a later LTX) behind the same words. The models themselves still work without it.

**Independent Test**: With the in-memory test generator, build one generator per tier. Check that each reports the tier and model it was given, and that the shared test suite passes for both.

**Acceptance Scenarios**:

1. **Given** a developer chooses the preview tier, **When** they look at the generator's description, **Then** it names the 2B model. Choosing the final tier names the 13B.
2. **Given** the in-memory test generator, **When** it is built for either tier, **Then** it behaves like the real one: same validation, same limits for that tier, same description fields. Tests can cover tier handling without a GPU.
3. **Given** spike 025 shows that a cheaper 13B run predicts its own full render, **When** the preview tier is chosen, **Then** it uses whichever preview mode the spike recommended. Either way the developer-facing choice stays "preview" or "final".

### Edge Cases

- **Only one model is downloaded.** Asking for the missing tier fails at build time and names what's missing. The other tier keeps working.
- **Both generators share a lock, and one job runs out of memory.** The job reports out-of-memory, as today. The other generator is unaffected and can still run.
- **A request exceeds the 13B's limits.** If the 13B's frame or pixel limits are lower than the 2B's, the request is refused with the existing "too long" or "invalid" errors; it is never quietly cut down.
- **The fp8 file is replaced by a different one, such as a third-party quantisation.** Verification fails, and the error says which file and what was expected.
- **The machine's GPU has no fp8 support at all.** The 13B still loads, because the conversion doesn't rely on fp8 hardware, or else it fails with a clear device error. It must never produce silently wrong output.
- **A scene (spec 024) uses the final tier.** It works unchanged. The scene's pictures and clip still share the lock.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The local adapter MUST be able to run the LTX-Video 0.9.8 13B distilled model as well as the 2B, from the official Lightricks fp8 file (`ltxv-13b-0.9.8-distilled-fp8.safetensors`).
- **FR-002**: A developer MUST be able to choose the model when building a local generator, either by tier (preview or final) or by naming the model.
  - The default stays the 2B, so existing callers are unaffected.
- **FR-003**: A generator MUST describe the model it actually runs: its name, its licence, and a fingerprint of its weights.
- **FR-004**: The 13B's files MUST be found and verified the way the 2B's are. A missing or wrong file fails the build with an error naming it. Another model's files are never substituted.
- **FR-005**: Each model MUST use its own defaults for the settings that differ: decode memory settings, and frame and pixel limits. The 13B's defaults MUST render a 121-frame 768 × 512 clip on a 24 GB card with the desktop running.
- **FR-006**: A 2B generator, a 13B generator and the image generator MUST be able to share one card through the existing GPU lock, alternating jobs without running out of memory and without new locking.
- **FR-007**: Requests, results, errors, cancellation and progress MUST behave the same for both models. Only speed, quality and model-specific limits may differ.
- **FR-008**: The in-memory test generator MUST be able to stand in for either tier, with the same description fields and that tier's limits, and the shared test suite MUST pass for both tiers.
- **FR-009**: The 13B's fp8 weights MUST produce exactly the values the official file stores.
  - The conversion MUST NOT depend on the broken fp8 conversion in the current version of the GPU library. Spike 025 found that library's kernel name doesn't match its compiled kernel.
- **FR-010**: The preview tier's meaning MUST follow spike 025's recommendation:
  - the 2B; or
  - the 13B at lower cost, if the spike shows that predicts its own final render.
  - Either way the developer-facing choice stays "preview" or "final".
- **FR-011**: The user guide and the crate's README MUST explain:
  - the tiers;
  - which files each needs and where to get them (official sources only);
  - the measured speed and memory of each;
  - the preview-then-final pattern, including that a text-only preview doesn't predict the final shot while an image-anchored one does.
- **FR-012**: No model files, downloads or reference code are added to the repository.

### Key Entities

- **Tier**: a quality level chosen by the caller (preview or final). It maps to a model and its settings.
- **Model variant**: one LTX model (2B or 13B) with its name, licence, expected files, fingerprint and default settings.
- **Generator description**: what a generator reports about itself (adapter, model, licence, fingerprint). It now varies by the model chosen.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: On the 24 GB card with the desktop running, a final-tier 5 s clip at 768 × 512 renders in under 90 s with the model loaded, without running out of memory. Spike 025 measured 61 s.
- **SC-002**: A preview-tier 5 s clip at 768 × 512 renders in under 40 s with the model loaded. Spike 025 measured 27 s for the 2B.
- **SC-003**: Within one program, a sequence of preview, still, final, preview, final on a shared lock completes with all five jobs succeeding.
- **SC-004**: Existing users of the 2B change no code: every test from specs 023 and 024 passes unchanged.
- **SC-005**: Switching a render from preview to final takes one changed setting in the caller's code.
- **SC-006**: The owner, viewing the same image-anchored shot as a preview and as a final, agrees the preview was a fair guide to the final's composition.

## Assumptions

- **The model is chosen when a generator is built, not per request.** A pipeline holds one generator per tier, and the shared GPU lock arbitrates between them.
  - Reason: this keeps the `VideoGenerator` port unchanged, matches the image adapter, and avoids loading two models into one worker.
  - A per-request tier can be added later if a caller needs it.
- **The 13B's text encoder comes from the same files the 2B uses.** The 13B file holds its own picture decoder.
- **Licence:** the 13B is under the same LTXV Open Weights License as the 2B, so nothing new is required to use it.
- **Out of scope:** the Wan 2.2 adapter (its own later spec, sized by spike 025), upscaling, LoRAs and cloud generation.
- **Workaround:** the fp8 conversion workaround stays until the GPU library fixes its fp8 conversion. Reporting that upstream is a follow-up, not part of this spec.
- **Hardware:** the measured numbers come from the owner's RTX 3090 Ti. Other cards are supported on a best-effort basis, and the limits in FR-005 are set for 24 GB.
