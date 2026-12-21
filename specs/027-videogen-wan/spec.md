# Feature Specification: Wan 2.2 adapter for mbr-videogen

**Feature Branch**: `027-videogen-wan`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21): "spec the Wan adapter". Earlier direction during spike 025 (2026-12-19): Wan 2.2 is "not bad at all", and "being able to pick and choose could be huge". Spike 025's recommendation: spec a Wan adapter when a project needs its look, its licence or its native size, starting from the spike's cost estimate.

## Context

`mbr-videogen` renders locally with LTX-Video only: the 2B for drafts and the 13B for previews and finals (spec 026). Spike 025 also ran Wan 2.2 TI2V-5B through the official Python code on the same machine (RTX 3090 Ti, 24 GB; 32 GB RAM). Every number is in `specs/025-video-model-spike/ledger.md`.

| At 768 × 512, 121 frames (5 s) | LTX 13B final | Wan 2.2 TI2V-5B |
|---|---|---|
| Render time per clip, model loaded | 61–63 s | 303–318 s |
| Peak card memory (with the desktop) | 21.3–21.5 GB | 19.6–22.1 GB |
| Peak RAM | 7.2 GB | 12.8–16.5 GB, with model offload |
| Owner's rating, from a description alone | 3.4 | **4.0** (best of the three) |
| Owner's rating, from a still | **5.0** | 3.2 |
| Licence | LTXV Open Weights (revenue threshold) | **Apache-2.0** |

What Wan offers, then, is the best clips from a description alone, and a licence with no revenue threshold. It costs about five times the render time. At its native 1280 × 704, denoising took about 14 minutes and then the official code's decode of the whole clip at once ran out of memory beside the desktop; a decode in tiles, as the LTX port already does, is needed.

The spike estimated the port at 3,000–4,000 lines, about the size of spec 023. Reused as is: the port, the test suite, the in-memory generator, tiers and provenance, the GPU lock, the worker, clip planning, looping, scenes, encoding, the safe weights loader and the tiling helpers. New: the umT5 text encoder, the Wan DiT, the Wan VAE with a tiled decode, the UniPC scheduler, and moving parts of the model between the card and RAM during a job.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Render a clip from a description with Wan (Priority: P1)

A developer whose shot starts from words, not a picture, wants Wan's clip. They point a local Wan generator at the official Wan 2.2 TI2V-5B files and send the same request they send to LTX: same request, same result type, same errors, same cancellation.

**Why this priority**: Clips from a description alone are where Wan beat both LTX models. It is the reason for the adapter.

**Independent Test**: On the GPU machine, build a Wan generator and render the spike's tavern prompt as a 121-frame clip at 768 × 512. Check that:
- the clip has 121 frames;
- the generator and the clip both name the Wan model and its fingerprint;
- the run stays within the card and the machine's RAM.

**Acceptance Scenarios**:

1. **Given** the Wan files are present and verified, **When** a developer asks for a 5 s clip at 768 × 512 from a description, **Then** they get a 121-frame clip, and its provenance names Wan 2.2 TI2V-5B and its fingerprint.
2. **Given** a 24 GB card with about 1.7 GB used by the desktop and 32 GB of RAM, **When** Wan renders at its default settings, **Then** neither the card nor the machine runs out of memory.
3. **Given** the Wan files are missing, incomplete or not the official ones, **When** the generator is built, **Then** building fails with an error naming the file. Another model is never used instead.
4. **Given** a render in progress, **When** the caller cancels, **Then** the job stops within one denoising step and releases the card, as LTX jobs do.

---

### User Story 2 - Choose between LTX and Wan in one program (Priority: P1)

A render pipeline keeps LTX and Wan side by side and picks per shot: Wan for a shot from a description, the LTX 13B for a shot from a still, the LTX 2B for quick drafts. Images from the image model come into the same flow. They all share one card without the caller managing memory.

**Why this priority**: The owner's point was the choice. An adapter that can't live beside LTX on one card doesn't give it.

**Independent Test**: In one program, build an LTX generator, a Wan generator and the image generator on one shared GPU lock. Run a draft, a still, a Wan clip and an LTX final in turn: every job should succeed, and no two should hold the card at once.

**Acceptance Scenarios**:

1. **Given** LTX and Wan generators on the same GPU lock, **When** jobs alternate between them, **Then** each completes. Only one model holds the card at a time, and a released model reloads when next needed.
2. **Given** code written against the video port, **When** it is handed a Wan generator instead of an LTX one, **Then** it works without change: the same request fields, limits checks, errors and progress.

---

### User Story 3 - Animate a still with Wan (Priority: P2)

A developer animates a picture with Wan, for its look or its licence, even though the LTX 13B rated higher from a still.

**Why this priority**: TI2V-5B does both modes in one model, so the port supports it at little extra cost. It matters less, because LTX is better from a still.

**Independent Test**: Render one spike still with Wan at 768 × 512, and check that the clip's first frame matches the still.

**Acceptance Scenarios**:

1. **Given** a still and a prompt, **When** Wan animates it, **Then** the clip opens on the still's composition.
2. **Given** a still whose size differs from the requested size, **When** Wan animates it, **Then** it is fitted the same way the LTX adapter fits stills.

---

### User Story 4 - Wan at its native size (Priority: P3)

A developer wants Wan's native 1280 × 704 and accepts about 14 minutes per clip.

**Why this priority**: The quality gain at native size was not measured: the spike's native clips never finished. It is useful for finals with no deadline, but it is the most expensive part of the adapter.

**Independent Test**: Render one 1280 × 704 clip on the 24 GB card with the desktop running.

**Acceptance Scenarios**:

1. **Given** a request at 1280 × 704, **When** Wan renders it, **Then** the decode completes within the card, in tiles, where the official code ran out of memory.

### Edge Cases

- **The Wan files are downloaded but the LTX ones aren't, or the other way round.** Each generator fails at build time only for its own missing files; the other keeps working.
- **RAM is tight.** Wan moves parts of the model to RAM between phases and peaked at 16.5 GB in the spike. If RAM runs out, the job fails with a clear out-of-memory error, not a crash of the whole program. Other generators keep working.
- **A request asks for a tier Wan doesn't offer** (see FR-006). It is refused with the existing "invalid request" error naming the tier, never quietly rendered at another tier.
- **A request exceeds Wan's frame or pixel limits.** It is refused with the existing "too long" or "invalid" errors, never cut down.
- **A clip length that doesn't fit Wan's frame step.** Durations map to frame counts by Wan's own rule (4k + 1), as LTX's do by theirs (8k + 1), and the clip records the frames it actually has.
- **A scene (spec 024) or a loop uses Wan.** Both work unchanged.
- **A cancel arrives while the model is moving between the card and RAM.** The job stops at the next safe point and leaves the card free.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: `mbr-videogen` MUST offer a local Wan 2.2 TI2V-5B generator behind the existing video port, from the official `Wan-AI/Wan2.2-TI2V-5B` files: DiT, umT5-XXL text encoder and VAE.
- **FR-002**: It MUST make clips from a description and from a still.
- **FR-003**: Requests, results, errors, cancellation, progress, looping and scenes MUST behave as they do with LTX. Only speed, quality and Wan's own limits may differ. Its frame count for a duration follows Wan's frame step.
- **FR-004**: Its files MUST be found and verified the way LTX's are. A missing or wrong file fails the build with an error naming it.
- **FR-005**: The generator MUST describe itself with the Wan model's name, its licence (Apache-2.0) and a fingerprint of its weights. Each clip records the model that rendered it.
- **FR-006**: Wan MUST offer the **final** tier: the official settings (50 steps, guidance, UniPC schedule). It MAY offer a cheaper **preview** tier, if one is measured to keep the final's shot, as spec 026 did for LTX. Any tier it doesn't offer is refused when the request is checked.
- **FR-007**: At 768 × 512, 121 frames, on a 24 GB card with the desktop running and 32 GB of RAM, a Wan clip MUST render without running out of memory on either. It MAY move parts of the model between the card and RAM during a job to do so.
- **FR-008**: The decode MUST work in tiles, so that a 1280 × 704 clip decodes within the card.
- **FR-009**: Wan, LTX and the image model MUST share one card through the existing GPU lock, with no new locking.
- **FR-010**: Wan's output MUST match the official code's within a stated tolerance, checked on fixed inputs for the text encoder, one DiT step, the scheduler and the VAE. This is how the LTX port was checked.
- **FR-011**: The in-memory test generator MUST be able to stand in for Wan, with its limits and description, and the shared test suite MUST pass for it.
- **FR-012**: The user guide and README MUST explain:
  - when to choose Wan over LTX, with the spike's ratings and timings;
  - its files and where to get them (official sources only);
  - its speed and memory;
  - its licence next to LTX's.
- **FR-013**: The Wan code MUST be opt-in, behind a feature separate from LTX's, so LTX users build none of it.
- **FR-014**: No model files, downloads or reference code are added to the repository.

### Key Entities

- **Wan model variant**: Wan 2.2 TI2V-5B, with its name, licence, expected files, fingerprint, frame step, limits and default settings.
- **Generator description and clip provenance**: as in spec 026, now able to name Wan.
- **Model offload**: which parts of the model are on the card during each phase of a job (text encoding, denoising, decoding).

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A 5 s clip at 768 × 512 renders in under 6 minutes with the model loaded, without running out of memory. The spike measured 303–318 s with the official code.
- **SC-002**: Peak RAM during a clip stays under 20 GB, leaving room for the desktop and the rest of the program on a 32 GB machine.
- **SC-003**: In one program on a shared lock, a sequence of LTX draft, still, Wan clip and LTX final completes with all four succeeding.
- **SC-004**: Rendering the spike's five shots from a description with Wan, the owner rates them on average no worse than the official code's clips (4.0 overall): the port loses no quality.
- **SC-005**: Switching a shot from LTX to Wan takes one changed line in the caller: which generator it uses.
- **SC-006**: Every existing test for LTX passes unchanged, and a build without the Wan feature compiles none of its code.
- **SC-007**: A 1280 × 704, 121-frame clip finishes within the card with the desktop running.

## Assumptions

- **One model, both modes.** TI2V-5B is the only Wan model in scope. The 14B Wan 2.2 models (two experts, about 27B in total) do not fit this machine, per the spike's sizing.
- **The text encoder may run on the CPU, quantised,** as LTX's T5 does, if the card can't hold it beside the DiT. Text embeddings can be computed once per prompt.
- **No change to the video port** is expected. If the frame step needs a new field on the request or result, that is the only change.
- **Out of scope:** Wan's 14B models, LoRAs, upscaling, cloud generation, and audio.
- **Hardware:** the numbers come from the owner's RTX 3090 Ti and 32 GB of RAM. Other cards are best effort.
- **Timing:** this spec is the size of spec 023, and most of the time goes into matching the official code's output.
