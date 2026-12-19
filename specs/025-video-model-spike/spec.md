# Feature Specification: Spike: the next local video model (LTX-Video 13B vs Wan 2.2)

**Feature Branch**: `025-video-model-spike`
**Created**: 2026-12-19
**Status**: Draft
**Input**: Pick a local video model that does better than the shipped LTX-Video 2B at hands, eyelids and blinks, and object permanence. Compare LTX-Video 0.9.8 13B distilled with Wan 2.2 on the RTX 3090 Ti, using the 2B as the baseline.

## Context

The 024 tavern loop showed where the shipped model (LTX-Video 0.9.8 2B distilled) falls short. Hands deform, eyelids and blinks go wrong, and objects change or vanish when they move behind something.

This spike is a **decision, not a feature**. It produces:
- measured clips;
- a comparison ledger;
- a blind rating by the owner;
- a recommendation, with the cost of bringing the winner into `mbr-videogen`.

Nothing it builds ships.

Facts known when this was written (2026-12-19):

- **LTX-Video 0.9.8 13B distilled** is from the same family and authors as the shipped 2B, uses the same 7-step distilled schedule, and has the same licence family as the 2B. The local reference port lists 13B presets beside the 2B, so the existing port may run it with a new configuration.
  - Its full-precision weights (about 26 GB) do not fit the 24 GB card.
  - The official 8-bit file (about 15.7 GB) would fit, but this GPU has no native 8-bit compute, so it needs a workaround: converting each layer as it runs, a quantised copy, or moving blocks between the CPU and the GPU.
- **Wan 2.2 TI2V-5B** makes both prompt→video and image→video. It is Apache-2.0, and its native size is 1280 × 704 at 24 fps.
  - Officially it fits a 24 GB card with memory offloading.
  - The reported time is about 9 minutes for 5 s at 720p on an RTX 4090.
  - There is no port in this project's language, so it is judged with the authors' reference code, which runs outside the repository.
- **Wan 2.2 A14B** (two 14B experts) is larger. It is in scope only if the 5B wins on quality and the A14B can be shown to fit.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - See the candidates side by side (Priority: P1)

The owner gets the same shots from every model and rates them without knowing which model made which. That gives a quality answer to "is it better with hands, eyes and object permanence?", not just "does it run?".

**Why this priority**: Quality is the reason for the spike. Without the owner's blind rating, nothing else decides.

**Independent Test**: Deliver a contact sheet of the clips under neutral labels (A, B, C), collect the owner's ratings, then reveal which model is which.

**Acceptance Scenarios**:

1. **Given** the fixed shot list and fixed seeds, **When** every model renders every shot, **Then** the owner receives the clips grouped by shot, labelled only by a letter that the spike records but does not show.
2. **Given** the owner's ratings for hands, eyes and blinks, object permanence, motion, and prompt adherence, **When** they are tallied, **Then** the ledger shows each model's score per shot and in total, and only then reveals which model each letter was.
3. **Given** a model that cannot render a shot (it runs out of memory, or its run fails), **When** the sheet is made, **Then** that cell is marked "not rendered", with the reason, and is not left out silently.

---

### User Story 2 - Know what each model costs to run here (Priority: P1)

The owner learns, for each candidate on this machine:
- how long a clip takes;
- how much GPU memory and RAM it uses;
- whether it can take turns with the image model on one GPU, as the shipped models do.

**Why this priority**: The best-looking model is no use if it takes far too long per clip or cannot share the card with picture generation.

**Independent Test**: Read the ledger: every model has its time per clip (models already loaded), its peak GPU memory, its peak RAM, and whether it can take turns with the image model, for every shot and size.

**Acceptance Scenarios**:

1. **Given** a model whose weights are already loaded, **When** it renders the 5 s tavern shot at 768 × 512, **Then** the ledger records the time, the peak GPU memory and the peak RAM for that run.
2. **Given** the image model and a candidate on one GPU, taking turns, **When** a still and then a clip are requested, **Then** the ledger records whether both complete without running out of memory, and how long the switch takes.

---

### User Story 3 - A recommendation the next spec can start from (Priority: P2)

The owner gets one recommendation (adopt a model, or keep the 2B) with its reasons. For the model recommended, the spike estimates the work to support it in the crate, and which parts already exist (the text encoder, the decoder, the scheduler, the scene and loop code).

**Why this priority**: It turns the measurements into the next spec. It comes after US1 and US2 because it depends on them.

**Independent Test**: The recommendation names one model, cites the ledger's numbers and the owner's ratings, and gives a size estimate split into reused and new parts.

**Acceptance Scenarios**:

1. **Given** the ratings and measurements, **When** the recommendation is written, **Then** it states the choice, the trade-off against the 2B in quality, time and memory, and the licence terms that bind users.
2. **Given** that no candidate beats the 2B by enough to justify its cost, **When** the recommendation is written, **Then** it says to keep the 2B, and lists what prompting and settings would help most.

### Edge Cases

- **A candidate does not fit the card in any form.** It is recorded as "does not fit", with the closest attempt's peak memory. Its quality is judged only if a lower-memory form ran.
- **A candidate fits only with offloading that makes it very slow** (over 10 minutes per 5 s clip). It is still rated for quality, and the time is reported as a fact for the owner to weigh.
- **Image→video works differently across models** (a first frame versus a conditioning image). Every model uses the same still. The ledger records how each one uses it.
- **A model's native frame rate or length rules differ.** Clips are compared at the closest equal length and frame rate, and the ledger records the differences.
- **The other GPU user needs the card mid-run.** Runs are coordinated first. A run that is interrupted is repeated, not mixed into the results.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The spike MUST compare three models: LTX-Video 0.9.8 2B distilled (the baseline), LTX-Video 0.9.8 13B distilled, and Wan 2.2 TI2V-5B. Wan 2.2 A14B is added only under the conditions in the Context section.
- **FR-002**: The spike MUST use one fixed shot list for every model:
  - **the tavern scene** (the 024 descriptions);
  - **hands**: a close-up of hands doing a fine task;
  - **eyes**: a face close-up with blinking and a change of gaze;
  - **occlusion**: an object passing behind another object and coming out unchanged;
  - **fast motion**: a quick action across the frame.
- **FR-003**: Every shot MUST be rendered prompt→video, and image→video from the same still made once by the shipped image generator. Seeds are fixed per shot and shared across models.
- **FR-004**: Every shot MUST be rendered at 768 × 512 and, where it differs, at the model's native size. The length is about 5 s at 24 fps, with the exact frame count recorded.
- **FR-005**: For every clip, the ledger MUST record:
  - the time to render with the models already loaded, and the load time separately;
  - the peak GPU memory and the peak RAM;
  - the model form used (precision or quantisation, and any offloading);
  - the outcome.
- **FR-006**: The spike MUST check whether each candidate can take turns with the image model on the single 24 GB card, in the same way the shipped models do, and record whether it fits and how long the switch takes.
- **FR-007**: The owner MUST rate each clip blind, from 1 to 5, on hands, eyes and blinks, object permanence, motion, and prompt adherence. The labels are revealed only after the ratings are recorded.
- **FR-008**: The ledger MUST record each candidate's licence terms that bind the project and its users. Examples are revenue thresholds, use restrictions, and attribution.
- **FR-009**: Model files MUST come only from the authors' official repositories or from mirrors whose bytes are verified against them. Checksums are recorded.
- **FR-010**: Nothing downloaded, and no reference code, MUST enter the repository. Throwaway environments live outside it and are listed so they can be removed.
- **FR-011**: Every GPU run MUST be coordinated with the other session that uses this GPU before it starts, and that session MUST be told when the run finishes.
- **FR-012**: The spike MUST end with a recommendation (US3), including a size estimate split into reused and new parts.

### Key Entities

- **Shot**: name, prompt→video description, image→video still and description, seed, and what it tests (hands, eyes, occlusion, motion, scene).
- **Run**: the model and its form, the shot, the mode, the size, the frame count, load time, render time, peak GPU memory, peak RAM, outcome, and the output file.
- **Rating**: a blind label, the shot, and five 1–5 scores.
- **Recommendation**: the chosen model or "keep the 2B", reasons with links to the ledger, licence notes, and the port estimate.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Every model is reported for every shot × mode × size, as a clip or as a recorded reason it was not made: at least 3 models × 5 shots × 2 modes at 768 × 512, which is 30 cells.
- **SC-002**: The owner can rate the whole contact sheet in one sitting of under 30 minutes, without knowing which model made which clip.
- **SC-003**: The recommendation names a single outcome, and every claim in it is backed by a ledger number or a rating.
- **SC-004**: If a candidate is recommended, it beats the 2B's average rating on hands, eyes and object permanence by at least 1 point out of 5, or the recommendation explains why a smaller gain is worth its cost.
- **SC-005**: The spike leaves no downloaded files or reference code in the repository, and it lists every throwaway location it created outside the repository.

## Assumptions

- The machine is the one used for 022–024: an RTX 3090 Ti (24 GB, about 3 GB used by the desktop), 32 GB of RAM, and 2.1 TB of free disk.
- The models need about 60–80 GB of downloads in all. Disk space is not a constraint.
- Judging Wan with its authors' reference code is fair: a port would aim to match it, not beat it.
- The 13B is tried in this order of preference, keeping the first form that fits. All of them start from official files:
  1. the official 8-bit file, converting each layer as it runs;
  2. a quantised copy made on this machine from the official full-precision file;
  3. offloading blocks.

  Third-party quantised copies cannot be byte-verified against an official file, so they are used only as an extra that is labelled unverified (amended during planning; see research R2).
- The 2B baseline is run through the shipped `mbr-videogen` path, so its numbers match the 023 and 024 ledgers.
- Timings are wall-clock times on a quiet card (desktop only). Time spent waiting for the other session is not counted.
- Out of scope: shipping an adapter, changing the video port, cloud services, training or fine-tuning, video upscaling and frame interpolation.
