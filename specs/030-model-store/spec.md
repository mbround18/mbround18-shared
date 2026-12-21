# Feature Specification: mbr-models, one place to download, verify and manage model files

**Feature Branch**: `030-model-store`

**Created**: 2026-12-21

**Status**: Draft

**Input**: Owner request (2026-12-21): "lets build a common crate for downloading and managing model files so we can spin this into a locally running service for thunderforge".

## Context

Three crates now run models on the owner's GPU, and a fourth is coming:

| Crate | Models | How it gets them today |
|---|---|---|
| `mbr-imagegen` (`local`) | Z-Image-Turbo | The caller passes a directory; the crate checks the files are there |
| `mbr-videogen` (`local`) | LTX-Video 0.9.8 2B and 13B, and Wan 2.2 (027) | The same, with a per-model check of the 13B file |
| `mbr-svggen` (029) | A vision-language model | Not yet: 029 needs it |

Nothing downloads. Each person fetches tens of gigabytes by hand, puts them in the right layout, and points each crate at them. Files are checked for presence, sometimes for shape, rarely against a known checksum. Each crate repeats this work in its own way.

This feature adds **one shared crate** that knows what files each model needs, where they officially come from, and what they must hash to. It fetches them on first use, verifies them, keeps them in one local store, and answers "what is installed, how big is it, is it intact". The generators ask it for a verified directory instead of trusting a path.

It is also the foundation for a **local model service** for ThunderForge: a long-running process on the GPU machine that installs and runs models for other programs. That service is a later spec. This crate gives it everything it needs to manage files: progress it can report, cancellation, and safe behaviour when two processes share one store.

## Clarifications

### Session 2026-12-21

- Q: What else besides published models does the store hold? → A: Three more kinds: **derived** files (a conversion of a model's files, such as the bf16 Z-Image copy, recorded with its source files and converter version), **adapters** (LoRAs and the like, recorded with the base model and revision they fit, licence and defaults such as strength and trigger words), and **assets** (small pinned files such as the fonts SVG rendering uses, so renders repeat across machines). Each is listed, verified, imported and removed like a model. Loading adapters into the generators is a later spec.
- Q: What layout does the store use? → A: It mirrors the Hugging Face hub cache layout (`models--org--name/` with `blobs/`, `snapshots/<revision>/` and `refs/`), defaulting to the standard Hugging Face cache and honouring `HF_HOME` and `HF_HUB_CACHE`, so existing downloads are the store and other tools (transformers, diffusers, mistral.rs, `huggingface-cli`) see the same files. On top of it: the crate's manifests (kind, source, revision, each file's size and SHA-256, licence, and the adapter or derived details) in a sidecar folder other tools ignore; entries that don't come from a Hugging Face repository (derived files, adapters from elsewhere, assets) live under a local namespace in the same layout; downloads honour the cache's own lock files; and every file is checked against its manifest's SHA-256 before it is used, whatever the layout says.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - A generator gets its model without manual steps (Priority: P1)

A developer builds a local generator with a model name. If the files aren't in the store they are downloaded from the official source and verified; then the generator loads them. The developer never arranges files by hand.

**Why this priority**: This is the request, and it removes the most error-prone step of every local generator.

**Independent Test**: With an empty store, ask for a small test model (a few files, published checksums). The files are downloaded, verified and returned as a directory; a second request returns the same directory with no network access.

**Acceptance Scenarios**:

1. **Given** an empty store, **When** a model is requested, **Then** each file is downloaded from its declared source, its size and checksum are verified, and only then does it appear in the store.
2. **Given** an installed model, **When** it is requested again, **Then** no network request is made.
3. **Given** offline mode, **When** a missing model is requested, **Then** the request fails at once with an error naming the missing model, and nothing touches the network.
4. **Given** a model whose source needs an access token, **When** a token is configured, **Then** it is sent to that source only, and it never appears in logs, errors or debug output.

---

### User Story 2 - Downloads are safe to interrupt and share (Priority: P1)

The owner downloads a 20 GB model over home internet. The download drops, the machine sleeps, or two programs ask for the same model at once. Nothing ends up corrupt, nothing is downloaded twice, and nothing half-written is ever loaded.

**Why this priority**: Model files are large enough that failures are normal, and a corrupt file that loads silently wastes a GPU session or crashes it.

**Independent Test**: Against a local test server: cut a download mid-file and restart it (it resumes); serve a file with the wrong bytes (it is refused and removed); start two requests for the same model at once (one downloads, the other waits and gets the same result).

**Acceptance Scenarios**:

1. **Given** an interrupted download, **When** it is retried, **Then** it resumes from where it stopped if the source allows, and otherwise starts the file again.
2. **Given** a file whose checksum doesn't match, **When** the download finishes, **Then** the file is deleted, the model is not installed, and the error names the file.
3. **Given** two requests for one model in one or two processes, **When** they run together, **Then** the files are downloaded once.
4. **Given** too little free disk space, **When** a download would start, **Then** it fails before downloading, saying how much space is needed.
5. **Given** a request is cancelled, **When** the download is running, **Then** it stops promptly and leaves a resumable partial file, never a file that looks complete.

---

### User Story 3 - See and manage what is installed (Priority: P2)

The owner asks what models are on the machine, how much space each takes, and whether they are intact, and removes the ones they no longer use.

**Why this priority**: The models fill hundreds of gigabytes, and the owner already spends effort reclaiming disk space.

**Independent Test**: Install two test models, list them (names, revisions, sizes, last use), verify them (one file altered beforehand is reported), remove one (its space is freed and the other still loads).

**Acceptance Scenarios**:

1. **Given** installed models, **When** they are listed, **Then** each shows its name, revision, size on disk and last use.
2. **Given** an altered or truncated file, **When** the store is verified, **Then** that model is reported as damaged with the file named, and is not handed to a generator until repaired.
3. **Given** a model in use by another process, **When** removal is asked for, **Then** it is refused, saying so.

---

### User Story 4 - Adopt files already on disk (Priority: P2)

The owner already has Z-Image, LTX-Video and other files downloaded for earlier specs. They add them to the store without downloading them again.

**Why this priority**: Re-downloading 60+ GB to adopt a new crate would be a waste of hours.

**Independent Test**: Point the store at a directory holding a model's files. Matching files are verified and adopted; a mismatched one is reported and not adopted.

**Acceptance Scenarios**:

1. **Given** a directory with a model's files, **When** it is imported, **Then** each file is checked against the model's declared size and checksum and moved or linked into the store, without network access.
2. **Given** a file that doesn't match, **When** it is imported, **Then** it is left where it is and reported.

---

### User Story 5 - Derived files, adapters and assets (Priority: P2)

The owner keeps the bf16 copy of Z-Image, a LoRA for the video model and the fonts SVG rendering uses in the same store as the models, and sees for each what it is, where it came from and what it fits.

**Why this priority**: These files are as large or as important as the models, and today they sit in loose folders with no record of their origin.

**Independent Test**: Record a derived file made from a test model by a stated converter version, an adapter for that model, and a font asset; list them with their kind and links; remove the source model and see the derived file reported as orphaned; verify all three.

**Acceptance Scenarios**:

1. **Given** a derived file, **When** it is recorded, **Then** its source files (by checksum) and converter name and version are kept, and it is reported stale when its source or converter changes.
2. **Given** an adapter, **When** it is recorded, **Then** the base model and revision it fits, its licence and its defaults are kept, read from the file's own metadata where present.
3. **Given** an asset, **When** a consumer asks for it by name, **Then** it gets the verified file, as for a model.
4. **Given** any of the three, **When** the store is listed or verified, **Then** it appears with its kind and is checked like a model.

---

### User Story 6 - The generators use the store (Priority: P2)

`mbr-imagegen`'s and `mbr-videogen`'s local generators can be built from a model name through the store, as well as from a directory as today.

**Why this priority**: The crate only pays off once the generators use it, and the service needs one way to install any model.

**Independent Test**: Build the local image and video generators from model names with a store holding their files; the existing tests and the GPU smoke tests pass unchanged.

**Acceptance Scenarios**:

1. **Given** a store with Z-Image installed, **When** the image generator is built by name, **Then** it loads the verified files.
2. **Given** existing code that passes a directory, **When** it is built, **Then** it works as before.

### Edge Cases

- A source moves or removes a file: the error names the model, the file and the source, and installed copies keep working.
- A model's declared revision is pinned: a newer upstream revision is never picked up silently.
- The store's directory is on another disk, or is read-only: listing and loading work; installing fails with a clear error.
- A process crashes mid-download: the next run sees the partial file and the stale lock and recovers.
- The clock or file times are wrong: last-use and pruning don't delete a model in use.
- A source sends a redirect to another host (normal for large-file hosting): it is followed, and the token is not sent to the other host.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The crate MUST describe each model by a manifest: a name, the official source and a pinned revision, and each file's path, size and checksum.
- **FR-002**: Generator crates MUST be able to ship their models' manifests, and consumers MUST be able to add their own.
- **FR-003**: The crate MUST download missing files from the declared source only, over HTTPS, and verify each file's size and checksum before it becomes visible in the store.
- **FR-004**: Downloads MUST resume after interruption where the source supports it, and MUST be cancellable, leaving only partial files that are never treated as complete.
- **FR-005**: Concurrent requests for the same model, in one process or several, MUST download it once; the others wait for the result.
- **FR-006**: The crate MUST check free disk space before downloading and refuse with the amount needed.
- **FR-007**: The crate MUST report progress (bytes done and total, per file and per model) to the caller as it goes.
- **FR-008**: The crate MUST support an offline mode in which it never touches the network.
- **FR-009**: Access tokens MUST be optional, sent only to the host they are for, and never appear in logs, errors or debug output.
- **FR-010**: The crate MUST list installed models with name, revision, size and last use; verify them; and remove them, refusing to remove a model in use.
- **FR-011**: The crate MUST import files already on disk after verifying them, without network access.
- **FR-012**: The store's location MUST be configurable, with a sensible per-user default.
- **FR-013**: `mbr-imagegen` and `mbr-videogen` local generators MUST be buildable from a model name through the store, keeping their current directory-based builders.
- **FR-014**: The crate MUST emit spans and events for downloads, verification and removal, with no tokens or full URLs carrying credentials.
- **FR-015**: The crate MUST meet the constitution: no `unsafe`, errors with stable codes, pedantic lints, no default features, pure Rust.
- **FR-016a**: The store MUST support three kinds besides models: derived files (with source checksums and converter name and version, reported stale or orphaned when those change or disappear), adapters (with base model and revision, licence and defaults, read from the file's metadata where present) and assets (small pinned files fetched and verified like models).
- **FR-016b**: The store MUST use the Hugging Face hub cache layout, defaulting to the standard cache location and honouring `HF_HOME` and `HF_HUB_CACHE`; keep its manifests in a sidecar folder other tools ignore; put entries without a Hugging Face source under a local namespace in the same layout; and honour the cache's lock files.
- **FR-016c**: Files placed in the store by other tools MUST be adopted only after their size and SHA-256 match a manifest.
- **FR-016**: Tests MUST run without the internet, against a local test server and small test files; no model file is committed to the repository.

### Key Entities

- **Model manifest**: a model's name, source, pinned revision and files.
- **Model file**: a path within the model, a size and a checksum.
- **Store**: the local directory of installed models, with its locks and partial downloads.
- **Installed model**: a verified copy of a manifest in the store, with its size and last use.
- **Kind**: model, derived, adapter or asset, with the details each kind records.
- **Progress**: bytes done and total for a file and a model, delivered as the download runs.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A developer builds a local image, video or SVG generator from a model name with no manual file steps.
- **SC-002**: An interrupted download of a multi-gigabyte file resumes and finishes without starting over, when the source supports resuming.
- **SC-003**: No damaged or partly downloaded file is ever handed to a generator, across a test suite that interrupts, corrupts and races downloads.
- **SC-004**: Adopting the owner's existing model files downloads nothing for any file that matches its manifest, and the existing Hugging Face cache is used in place without copying.
- **SC-007**: A model fetched by the store loads in a Hugging Face tool pointed at the same cache, and one fetched by such a tool is adopted by the store after verification.
- **SC-005**: Listing and verifying the store answer within seconds for listing and within the time to read the files once for verifying.
- **SC-006**: The image and video generators' existing tests pass unchanged after they adopt the store.

## Assumptions

- Official sources are the model publishers' own repositories (today mostly Hugging Face), pinned to a revision. Mirrors are out of scope.
- The default store is the standard Hugging Face cache (as decided in Clarifications); the owner may point it at a larger disk with `HF_HOME` or `HF_HUB_CACHE`.
- The access token for gated models is read from the environment or the standard token file of the source, as the spikes did, and is never printed.
- The ThunderForge-facing local model service, which installs and runs models for other programs, is a later spec; this crate provides the file-management side of it, including progress and multi-process safety.
- Conversions (bf16 copies, fp8 handling) stay in the generator crates; the store records their output as derived files.
- A Hugging Face cache clean-up run by another tool may remove files the store expects; the store then reports the entry as damaged or missing and fetches it again, and never loads a partial set.
- Licence and terms acceptance for gated models stays with the person; the crate does not accept terms on their behalf.
