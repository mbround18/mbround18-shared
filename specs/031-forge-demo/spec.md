# Feature Specification: forge-demo, an offline proof pipeline across text, image, SVG and video

**Feature Branch**: `031-forge-demo`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21): "id like thunderforge to implement this in a full spec offering a few things image gen, video gen, svg gen, and id also like to have it use the model cycling and build a lore / text generation allowing a fully offlineable suite of tools to communicate with thunderforge letting it extend the feature sets. we could build a little proof app here under ./apps/ for a demo letting us get a pipeline going to validate".

## Context

ThunderForge will build the real service: a fully offline local process that offers lore and text, pictures, vector art and clips to other tools, cycling models on one GPU. That is ThunderForge's spec, in its repository. This repository supplies the parts:

| Part | Crate | Spec |
|---|---|---|
| Pictures | `mbr-imagegen` (`local`, Z-Image-Turbo) | 022 |
| Clips | `mbr-videogen` (`local`, LTX-Video 2B/13B; Wan 2.2) | 023–027 |
| Vector art | `mbr-svggen` (author and trace routes) | 028 |
| Lore and text | `mbr-textgen` (in-process language model) | 029 |
| Model files | `mbr-models` (download, verify, store) | 030 |
| Sharing the card | `GpuLock` with exclusive residency (in `mbr-imagegen`) | 023 |

Each part is tested on its own. Nothing yet proves they work **together**: one process, one 24 GB card, the models taking turns, no network, one theme flowing through every stage. This feature is a small proof app under `apps/` that does exactly that, so problems show up here before ThunderForge builds on the parts.

It is a demo and a validation harness, not a product: a thin layer over the crates, as the repository's `apps/` rule asks.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - One theme through every stage, offline (Priority: P1)

The owner runs the demo with a theme ("a drowned city") and the network off. It writes the city's lore, draws a key picture from it, makes a vector emblem for it, and animates the picture into a short clip, then shows everything on one page.

**Why this priority**: This is the proof: every part, together, offline, on the owner's card.

**Independent Test**: With every model installed and the network disabled, run the demo on three themes. Each run produces the lore text, a picture, an SVG (vector-only) and a clip, and a page that shows them with timings.

**Acceptance Scenarios**:

1. **Given** installed models and no network, **When** the demo runs a theme, **Then** each stage's result is written, and the run report lists each stage's time and the model it used.
2. **Given** one GPU, **When** the stages run, **Then** each model is loaded when its stage starts and the previous one released, with no out-of-memory error.
3. **Given** a later stage, **When** it starts, **Then** it uses the earlier stages' results: the picture's description comes from the lore, the emblem from the lore, the clip from the picture.
4. **Given** the run finishes, **When** the owner opens the page, **Then** they see the lore, the picture, the SVG and the clip side by side, with the run report.

---

### User Story 2 - The pipeline runs in CI without a GPU (Priority: P1)

A developer changes one of the crates and CI runs the same pipeline with the in-memory generators, proving the stages still fit together.

**Why this priority**: The real run needs the owner's card; the wiring must be checked on every change.

**Independent Test**: Run the demo in its test mode in CI (no GPU, no network, no models); every stage runs with in-memory generators and the page and report are produced.

**Acceptance Scenarios**:

1. **Given** test mode, **When** the demo runs, **Then** it finishes in seconds and its output has the same shape as a real run.

---

### User Story 3 - First run installs the models (Priority: P2)

On a fresh machine with the network on, the owner runs the demo once; it fetches and verifies the models it needs through the model store, then runs. Later runs work offline.

**Why this priority**: It proves the store (030) serves every crate, which ThunderForge will rely on.

**Independent Test**: With an empty store, run the demo with downloads allowed; then run it again offline. Both succeed; the second downloads nothing.

**Acceptance Scenarios**:

1. **Given** an empty store and downloads allowed, **When** the demo runs, **Then** it reports each model's download progress, then runs the stages.
2. **Given** offline mode and a missing model, **When** the demo starts, **Then** it stops before any stage, naming the missing models.

---

### User Story 4 - Choose stages and models (Priority: P3)

The owner runs only some stages (lore and emblem, say), or picks the preview or final video model, to compare results or save time.

**Why this priority**: Useful for exploring, but the full run is the proof.

**Acceptance Scenarios**:

1. **Given** a list of stages, **When** the demo runs, **Then** only those run, and stages whose input is missing say so.
2. **Given** a video model choice, **When** the clip stage runs, **Then** it uses that model and the report says which.

### Edge Cases

- A stage fails (out of memory, a bad answer): the run stops that stage, records why, frees the card, and continues with stages that don't depend on it.
- The run is interrupted: the stage running is cancelled, the card freed, and completed results are kept.
- The lore model writes something unusable as a picture description: the picture stage uses the theme itself and notes it.
- ThunderForge or another program is using the GPU: the demo waits for the card or fails with a clear message, without disturbing the other program's work.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The demo MUST run four stages from one theme: lore text, a picture, a vector emblem and a clip, each feeding the next as described in User Story 1.
- **FR-002**: The demo MUST run with no network once its models are installed, and MUST support an explicit offline mode.
- **FR-003**: The demo MUST run every model in its own process on one GPU, cycling them so only the current stage's models are loaded.
- **FR-004**: The demo MUST get its model files through the model store (030).
- **FR-005**: The demo MUST write each result, a machine-readable run report (stage, model, time, outcome, peak GPU memory where known) and a page that shows the results with the report.
- **FR-006**: The demo MUST have a test mode with in-memory generators that runs in CI with no GPU, network or models.
- **FR-007**: The demo MUST be cancellable, freeing the card and keeping finished results.
- **FR-008**: The demo MUST stay a thin layer: stage logic it needs that a service would also need belongs in the crates, not the app.
- **FR-009**: The demo MUST meet the repository's rules for apps: built in the workspace, linted, no model files committed, no default network access beyond the model store.

### Key Entities

- **Theme**: the one input.
- **Stage**: lore, picture, emblem or clip; its input, its model, its result and its outcome.
- **Run report**: the stages' outcomes, times and models, as data and as a page.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Three themes run end to end offline on the RTX 3090 Ti, each producing all four results with no out-of-memory error.
- **SC-002**: A full run takes under 10 minutes on the RTX 3090 Ti with the preview video model (the first run sets the baseline; the owner may revise it).
- **SC-003**: The test-mode pipeline runs in CI in under a minute.
- **SC-004**: The owner judges the four results of at least two of three themes as belonging together (same subject, consistent look).
- **SC-005**: ThunderForge confirms the demo's wiring answers its service spec's questions about model cycling and offline operation.

## Assumptions

- The demo depends on 029 (lore) and 030 (model store); it can start with the stages that exist and add lore when 029 lands.
- ThunderForge is told before GPU runs, as for the earlier spikes.
- The page is static files the demo writes; serving them on the LAN for rating reuses what the 026 gallery did.
- The lore stage writes a draft the owner reviews, matching ThunderForge's rule that generated text is a draft a person accepts or discards, never narration or live characters.
- ThunderForge's service is its own spec in its own repository (an extension of its existing local AI suite, after its specs 123 and 124); the demo neither replaces nor constrains it, and its lessons go to ThunderForge as notes.
