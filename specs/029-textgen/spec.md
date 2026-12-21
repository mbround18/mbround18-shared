# Feature Specification: mbr-textgen, an in-process language model for lore and SVG (spike, then crate)

**Feature Branch**: `029-textgen`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21): "like our video gen and image gen can it download its own model and run it natively in rust without a secondary service", then "spec 029 with the spike". Owner direction from 028: no vendor lock-in, and the model runs on the owner's GPU. Then (2026-12-21): ThunderForge will build a fully offline local service offering image, video, SVG and "lore / text generation", with model cycling on one GPU; this repo supplies the crates and a proof app (031).

## Context

`mbr-svggen`'s author route (028) talks to a model through the vendor-neutral `LanguageModel` port. Today its only adapter (`author-chat`) needs a model server running beside the application (llama.cpp, Ollama, vLLM). `mbr-imagegen` and `mbr-videogen` don't work like that: their local generators load the model into the application itself and run it on the GPU. The owner wants the same here: the crate fetches its model, verifies it and runs it in-process, with no second service to install or keep running.

The model has two jobs in the loop: it writes SVG (text) and it critiques renders (images). So it has to be a **vision-language** model, or two models (a text author and a vision critic) that fit on the card together or take turns.

Engines that can run a model inside a Rust process:

| Engine | Pure Rust | Vision models | Fit here | Main risk |
|---|---|---|---|---|
| `candle` (already used by imagegen and videogen) | Yes | Depends on what `candle-transformers` ships at our version; otherwise we port one | Best: one tensor library, one CUDA build, the existing `GpuLock` | Porting a vision model is real work (as Z-Image and LTX were) |
| `mistralrs` crate (the library, not its server) | Yes | Several, with chat templates and tokenisers handled | Good, if it builds next to our candle | It may pin its own candle, giving two candles in one build |
| llama.cpp bindings | No (C++ through cmake) | Many | Poor: cuts against the pure-Rust direction | Build complexity, `unsafe` FFI |
| CPU-only GGUF runners | Yes | Few | Poor: too slow for a multi-round loop | Speed |

None of these has been measured on our card and toolchain, so this feature **starts with a spike**. The spike's outcome picks the engine and the model; the adapter follows.

Lore and text generation (stories, descriptions, names, dialogue for ThunderForge) needs the same thing: a model loaded in-process, on the same card, cycling with the image and video models. So the model port leaves `mbr-svggen` for its own crate, **`mbr-textgen`**, as 028's research planned once a second user appeared:

- the vendor-neutral `LanguageModel` port (`Message`, `Role`, `Part::Text`/`Part::Png`), moved from `mbr-svggen`, which then depends on it;
- the served adapter (`author-chat` today) moved with it, renamed for its new home;
- the in-process adapter this spike chooses;
- text generation on top: a request (instructions, a prompt, a length limit, optional seed), streaming of the answer as it is written, cancellation, and the stable error codes the other generator crates use.

Model files come from spec 030 (`mbr-models`), the shared crate for downloading, verifying and managing model files. The spike may fetch files by hand into `~/development/spikes/029/`, never into the repository.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Pick the engine and the model on evidence (Priority: P1)

The owner wants to know which way of running a model in-process works on their RTX 3090 Ti, and which model draws the best SVG within the card's memory, before any adapter is written.

**Why this priority**: Everything else depends on this choice, and each candidate has a risk that only a build and a run reveal.

**Independent Test**: The spike's ledger lists, for each candidate engine and model:
- whether it builds in this workspace with our toolchain and lints, and what it adds to the dependency graph and `make deny`;
- whether it loads a vision-language model and answers a request with text and a PNG;
- its peak GPU memory and its speed (tokens per second, time per authoring round);
- the ten-prompt set from 028 authored through `AuthorGenerator` with it, saved for rating.

The spike ends with a written recommendation, and the owner confirms it.

**Acceptance Scenarios**:

1. **Given** the candidates, **When** the spike runs, **Then** each has a ledger entry with build, load, memory, speed and output results, or the reason it was dropped.
2. **Given** the ledger, **When** the owner reads the recommendation, **Then** it names one engine and one model (or an author and critic pair) with the evidence for them.

---

### User Story 2 - Lore and text on the owner's GPU (Priority: P1)

ThunderForge asks for "the history of a drowned city, 300 words, in the voice of a travelling scholar" and gets the text streamed back as it is written, from a model running inside the process, with no network.

**Why this priority**: The owner wants lore and text generation in the offline suite, next to pictures, clips and SVG.

**Independent Test**: With the network off and the model installed, generate a set of ten lore prompts (history, character, place, item, dialogue, and so on); each streams its text, respects its length limit, and can be cancelled mid-answer.

**Acceptance Scenarios**:

1. **Given** an installed model and no network, **When** a text request is made, **Then** the answer streams back piece by piece and ends within its length limit.
2. **Given** a seed, **When** the same request is repeated, **Then** the answer is the same.
3. **Given** an answer in progress, **When** it is cancelled, **Then** the stream ends with `cancelled` promptly and the GPU is free by the next generation step.

---

### User Story 3 - Author SVG with no second service (Priority: P1)

A developer enables a feature, names a model, and gets vector pictures from the author route. The first run downloads and verifies the model files; later runs load them from the local store. No server runs beside the application.

**Why this priority**: This is the request.

**Independent Test**: On a machine with no model server installed, run the ten-prompt set through `AuthorGenerator` with the in-process adapter. Every result is vector-only and the process list shows no helper process.

**Acceptance Scenarios**:

1. **Given** an empty model store, **When** the generator is built, **Then** the model files are downloaded from the official source, verified, and loaded; a second build loads them without downloading.
2. **Given** a loaded model, **When** a request is cancelled, **Then** the call returns `cancelled` promptly and the GPU is free again within one generation step.
3. **Given** the image or video generator holding the GPU, **When** an SVG request arrives, **Then** the GPU is shared through the existing `GpuLock`, as the image and video generators share it.
4. **Given** the GPU runs out of memory, **When** a request fails, **Then** it returns `out_of_memory` and the next request works.

---

### User Story 4 - Swap between in-process and served models (Priority: P2)

A developer moves from a local server to the in-process model, or back, without changing the code that makes pictures.

**Why this priority**: The owner wants no lock-in, to a vendor or to a way of running models.

**Independent Test**: The same application code runs the testkit suite and the ten-prompt set with `author-chat` and with the in-process adapter; only the wiring line differs.

**Acceptance Scenarios**:

1. **Given** an application built on `DynSvgGenerator`, **When** the adapter changes, **Then** no other code changes.

### Edge Cases

- The model needs more memory than is free: the load fails with a clear error naming the memory needed, not a crash.
- The download is interrupted: the next attempt resumes, and a partly downloaded file is never loaded.
- A downloaded file doesn't match its checksum: it is refused, removed and reported.
- The model answers without an SVG block, or with a cut-off one: the loop's existing retry handles it, as for served models.
- The model writes a very long answer: generation stops at the answer limit and the round counts as unusable.
- No GPU (CI): the adapter builds and its unit tests run without one; live tests are ignored by default.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The spike MUST measure each candidate engine and model on the owner's card for build, load, peak memory, speed and output, and record the results in a ledger.
- **FR-002**: The spike MUST end with a recommendation the owner confirms before the adapter is built.
- **FR-003**: The `LanguageModel` port and the served adapter MUST move from `mbr-svggen` into `mbr-textgen`, and `mbr-svggen` MUST use them from there, with `AuthorGenerator`'s behaviour and tests unchanged.
- **FR-003a**: `mbr-textgen` MUST offer text generation: instructions, a prompt, a length limit and an optional seed in; the text streamed out as it is written; a final result with what was used (model, seed, length, why it stopped).
- **FR-003b**: Text generation MUST use the same stable error codes as the other generator crates, and a health check.
- **FR-004**: The adapter MUST run the model inside the application process, with no server or helper process.
- **FR-005**: The adapter MUST get its model files through `mbr-models` (030): downloaded from the official source on first use, verified, and loaded from the local store afterwards.
- **FR-006**: The adapter MUST accept text and PNG images, so one model can author and critique.
- **FR-007**: The adapter MUST share the GPU with the image and video generators through `GpuLock`, and support `release()` to free the card.
- **FR-008**: The adapter MUST return `cancelled` promptly on cancellation and stop GPU work by the next generation step.
- **FR-009**: The adapter MUST map out-of-memory to `out_of_memory` and recover for the next request.
- **FR-010**: The adapter MUST cap the answer length, and report the model it runs through `label()` for provenance.
- **FR-011**: The adapter MUST sit behind its own feature, off by default, with a CUDA variant as imagegen and videogen have.
- **FR-012**: The adapter MUST meet the constitution: no `unsafe` in the crate, errors with stable codes, pedantic lints, no default features.
- **FR-013**: No model file and no reference code may be committed to the repository.

### Key Entities

- **Candidate**: an engine and a model (or an author and critic pair) under test.
- **Ledger entry**: a candidate's build, load, memory, speed and output results.
- **Text request / text result**: what is asked for, and the streamed answer with its record.
- **Local model**: the in-process adapter: the loaded model, its tokeniser and chat format, its answer limit and its GPU lock.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: The ledger covers at least two engines and at least two models, each with every measurement or a recorded reason for dropping it.
- **SC-002**: The chosen model authors each of the ten prompts in under 3 minutes for 3 rounds on the RTX 3090 Ti (the spike may revise this target with the owner, as spike 025 did).
- **SC-003**: All ten results are vector-only and under 200 KB.
- **SC-004**: The owner rates the in-process results at least as good as the same model served through `author-chat` (the same weights should give the same quality).
- **SC-005**: A second build loads from the local store with no network access.
- **SC-007**: Ten lore prompts each stream their first words within 5 seconds of the request once the model is loaded, and finish within their length limits.
- **SC-006**: The image, video and SVG generators run one after another on the same card in one process without running out of memory.

## Assumptions

- The card is the RTX 3090 Ti (24 GB) with 32 GB of system memory, shared with the desktop (about 1.7 GB), as in specs 022–026.
- ThunderForge is told before GPU work and its OK is awaited, as for the earlier spikes.
- Candidate models are open-weights vision-language models small enough for 24 GB (7–12 billion parameters, possibly quantised). The spike confirms names, licences and official sources at the time.
- Spec 030 lands first, or alongside the adapter; the spike does not need it.
- The served adapter stays; this adds a second adapter, it doesn't replace the first.
- `mbr-svggen` is unreleased (028 lands in the next tag), so moving the port is not a breaking change for any consumer.
- ThunderForge's service (its own spec, in its own repository) is the main consumer; the proof app (031) validates the pipeline here.
- ThunderForge (owner, 2026-12-21) grows its existing local AI suite (the paired worker from its spec 112) with text, SVG and video beside pictures, after its specs 123 and 124. Text there only produces **drafts a person asks for and then accepts or discards**: never narration or live characters. This crate's requests and examples follow that use.
