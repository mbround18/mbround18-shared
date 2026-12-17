# Feature Specification: mbr-imagegen, an image-generation port with ComfyUI and in-memory adapters

**Feature Branch**: `019-mbr-imagegen`

**Created**: 2026-12-17

**Status**: Draft

**Input**: User description: "New crate `mbr-imagegen` per the inbox proposal `specs/inbox/2026-12-17-mbr-imagegen.md`, approved by the owner on 2026-12-17. It came from ThunderForgeVTT spec 112, which generates pictures on a person's own GPU: a worker program on their machine drives a local ComfyUI and sends the result back to the server. The generic part moves here: (1) an agnostic port: 'give me one picture for this description at this size', with a request, a result, a generator description, a health check and stable error codes; (2) a ComfyUI adapter speaking ComfyUI's HTTP API (system stats, prompt submission, history, view, queue, interrupt), whose cancellation interrupts only its own run so the person's other ComfyUI work is never touched; (3) an API-format workflow loader that puts typed values into `$prompt`, `$negative_prompt`, `$seed`, `$width` and `$height` placeholders in the parsed JSON tree, so a description can never change the workflow's shape, refuses a workflow with no `$prompt` or an ambiguous output node, and fingerprints the file with SHA-256; (4) a deterministic in-memory adapter for tests (a fixed PNG; slow, failing, out-of-memory and unreachable switches; honours cancellation). Acceptance: a conformance suite runs against the in-memory adapter and a fake ComfyUI and proves prompt cancellation that touches only its own run; a prompt containing quotes, braces and `$seed` leaves the tree's shape unchanged; the byte cap is enforced while the result streams in; errors map to stable codes and their messages carry no address, key or prompt; the crate emits tracing events only and initialises no telemetry. ThunderForge's worker loop and protocol types stay in ThunderForge. Not blocking: ThunderForge keeps a local copy marked `TODO(shared): mbr-imagegen` until a tag carries this crate."

## Context

ThunderForgeVTT spec 112 lets a game master generate pictures on their own GPU. A small worker program on their machine claims a job from the ThunderForge server, asks a local ComfyUI for one picture, and uploads it. Most of that code is not about ThunderForge. It is a port ("one picture for this description at this size"), an adapter for ComfyUI, a loader for ComfyUI workflow files, and a fake for tests. Any of our projects that wants local image generation would write all four again.

This spec moves those four pieces into the shared catalogue as one crate. The job protocol between the worker and the ThunderForge server, and the worker loop itself, stay in ThunderForge. The working copy ThunderForge ships today is the behaviour baseline, and its tests come along.

The port follows the shape `mbr-mail` set for outbound email: one port trait, a cloneable object-safe handle that also answers health checks, and adapters behind cargo features in the same crate (Constitution I and III).

## Clarifications

### Session 2026-12-17

- Q: Should the port and its adapters ship as one crate with adapter features, or as a core crate plus a separate ComfyUI adapter crate? → A: One crate, `mbr-imagegen`, with `comfyui` and `mem` features (owner-confirmed 2026-12-17).
- Q: Should any feature be on by default? → A: No default features; consumers enable `comfyui` (and `mem` for tests) explicitly (owner-confirmed 2026-12-17).
- Q: Should the port be a boxed-future trait object, as proposed, or native async methods with a cloneable object-safe handle? → A: Native async methods with a cloneable handle that also implements the shared health check, like `mbr-mail` (owner-confirmed 2026-12-17).

## User Scenarios & Testing *(mandatory)*

The "user" is a developer on a consuming project (ThunderForge's local worker first), and the person whose machine runs ComfyUI.

### User Story 1 - Generate one picture through a port, with a fake for tests (Priority: P1)

A developer writes code that needs "one picture for this description at this size" and does not want that code to know which backend draws it. They program against the port: describe the generator, check its health, and ask for one picture with a description, an optional negative description, a size, an optional seed, a run label and a byte cap. They get back the picture's bytes, its content type and the seed that was used, or an error with a stable code. In tests they swap in the in-memory generator, which returns a fixed picture and can be told to be slow, to fail with a given code, to run out of memory or to be unreachable.

**Why this priority**: The port is what every consumer depends on, and the in-memory generator lets them test their own code (ThunderForge's worker loop) with no GPU and no ComfyUI. It is useful on its own before any real backend exists.

**Independent Test**: Build the in-memory generator and run the shared conformance suite against it: a normal request returns a PNG within the byte cap, each switch produces its error code, a cancelled slow request returns `cancelled` promptly, and the same inputs give the same bytes every time.

**Acceptance Scenarios**:

1. **Given** the in-memory generator, **When** a developer asks for a picture, **Then** they receive the same fixed PNG bytes every time, with content type `image/png` and the seed that was used.
2. **Given** a request with a seed, **When** a picture is generated, **Then** the result reports that seed. **Given** no seed, **Then** the generator picks one and reports it.
3. **Given** the in-memory generator set to be slow, **When** the caller cancels the run, **Then** the call returns `cancelled` promptly, without waiting out the delay.
4. **Given** the in-memory generator set to fail, to run out of memory or to be unreachable, **When** a picture is requested (or health is checked, for unreachable), **Then** the error carries the matching stable code.
5. **Given** a byte cap smaller than the fixed picture, **When** a picture is requested, **Then** the call fails with `bad_output` and returns no bytes.
6. **Given** any generator, **When** the developer wires it into a service built on `mbr-server`, **Then** its health shows up in readiness through the shared health-check contract with no extra glue.

---

### User Story 2 - Drive a local ComfyUI safely (Priority: P1)

A developer points the ComfyUI adapter at a ComfyUI address with a loaded workflow and a model label. A picture request submits the filled workflow under the run label, waits for it to finish, and streams the result back under the byte cap. Cancelling the request stops only this run: if it is executing, ComfyUI is told to interrupt; if it is still queued, it is removed from the queue. Anything else the person has queued or running in ComfyUI is left alone.

**Why this priority**: It is the real backend and the main reason the crate exists. The person's own ComfyUI is shared with their other work, so touching anything but our own run is unacceptable.

**Independent Test**: Run the conformance suite against a fake ComfyUI that answers system stats, submission, queue, history and view, and that can return node errors, an error status, an out-of-memory message, slowness or no answer at all. Check each outcome's error code, check that the byte cap holds while streaming, and record which interrupt or delete calls the fake received after a cancel.

**Acceptance Scenarios**:

1. **Given** a reachable ComfyUI, **When** health is checked, **Then** it succeeds. **Given** nothing listening at the address, **Then** it fails with `generator_unreachable`.
2. **Given** a valid workflow, **When** a picture is requested, **Then** the adapter submits the filled workflow with the run label as ComfyUI's client id, waits for the run to finish, fetches the output image, and returns its bytes, content type and the seed used.
3. **Given** ComfyUI rejects the submission (node errors or an error status), **When** a picture is requested, **Then** the call fails with `workflow_refused`, and the reason names what ComfyUI objected to without the prompt text or the address.
4. **Given** the run fails with an out-of-memory message, **When** the result is read, **Then** the call fails with `out_of_memory`.
5. **Given** a result larger than the byte cap, **When** it streams in, **Then** the adapter stops reading as soon as the cap would be crossed and fails with `bad_output`. It never holds more than the cap in memory.
6. **Given** this run is executing, **When** the caller cancels, **Then** the adapter sends one interrupt, returns `cancelled` promptly, and sends no interrupt while another run is executing.
7. **Given** this run is still queued behind someone else's, **When** the caller cancels, **Then** the adapter deletes only this run from the queue, sends no interrupt, and the other run continues.
8. **Given** ComfyUI stops answering mid-run, **When** the adapter's own time limit passes, **Then** the call fails with `timeout` (or `generator_unreachable` if the connection is refused).

---

### User Story 3 - Load a workflow file that a description cannot rewrite (Priority: P2)

A person exports a workflow from ComfyUI in API format and marks the values to fill with whole-string placeholders: `"$prompt"` (required), `"$negative_prompt"`, `"$seed"`, `"$width"` and `"$height"`. The developer loads it once at start-up. Loading refuses a file that is not JSON, not in API format, has no `$prompt`, or has no single clear output node (unless the caller names one). Filling replaces placeholder values in the parsed tree with typed values, so a description full of quotes, braces or the text `$seed` stays one string. The loaded workflow carries a SHA-256 fingerprint, which the generator reports so a consumer can record which workflow drew a picture.

**Why this priority**: The ComfyUI adapter depends on it, but it is pure logic with no network and can be built and tested first. It is P2 only because it has no value to a consumer on its own.

**Independent Test**: Load fixture workflows: a valid one, one with no `$prompt`, one with two save nodes, one with two save nodes and a named output node, one in ComfyUI's UI format, and one that is not JSON. Fill the valid one with a hostile description and compare the filled tree's shape with the original's.

**Acceptance Scenarios**:

1. **Given** a valid API-format workflow, **When** it is loaded, **Then** it reports a fingerprint of the form `sha256:<hex>` over the file's bytes, and loading the same bytes again gives the same fingerprint.
2. **Given** a workflow with no `$prompt` placeholder, **When** it is loaded, **Then** loading fails and says the placeholder is missing.
3. **Given** a workflow with no save node, or several save nodes and no named output node, or a named output node that does not exist, **When** it is loaded, **Then** loading fails and says which of the three it is.
4. **Given** a workflow saved in ComfyUI's UI format, or bytes that are not JSON, **When** it is loaded, **Then** loading fails and tells the person to export it in API format (or that it is not JSON).
5. **Given** a description containing `"`, `}`, `\` and the text `$seed`, **When** the workflow is filled, **Then** the filled tree has exactly the same nodes, keys and value types as the original. Only placeholder values changed, and the description appears verbatim as one string.
6. **Given** `$seed`, `$width` and `$height` placeholders, **When** the workflow is filled, **Then** they become numbers, not strings.

### Edge Cases

- **Width, height or byte cap of zero.** Rejected before anything is sent to a backend, with code `other` and a message naming the field (codes are listed in FR-008).
- **Optional placeholders absent.** A workflow without `$negative_prompt`, `$seed`, `$width` or `$height` loads; the matching request values are ignored. The generator still reports the seed it chose, or none when the workflow has no `$seed`.
- **A placeholder inside a longer string** (`"a $prompt here"`) is not a placeholder and is left alone. Only a whole string value is filled.
- **Cancel before submission, or after completion.** Before: returns `cancelled` and sends nothing. After the result is complete: the result is returned; cancellation that arrives too late is not an error.
- **Cancel when the queue cannot be read.** The adapter sends no interrupt (it cannot prove the running prompt is its own) and still returns `cancelled`. The run may finish in ComfyUI; its output is not fetched.
- **ComfyUI history shows the run finished but with no image** from the output node: `bad_output`.
- **Output that is not an image content type** from the view endpoint: `bad_output`.
- **A ComfyUI address with a path prefix** (behind a reverse proxy) is respected for every endpoint.
- **Plain HTTP to a non-loopback address** is allowed. ComfyUI on a LAN machine is the common case and carries no credential. The adapter sends no secret.
- **ComfyUI busy** (a queue the adapter cannot get into) maps to `other`, not a dedicated code, as in the baseline.
- **Very long descriptions** pass through unchanged; the crate sets no length limit. Consumers enforce their own.

## Requirements *(mandatory)*

### Functional Requirements

**Common**

- **FR-001**: The capability MUST ship as one crate, `mbr-imagegen`, under `crates/`, with the ComfyUI adapter behind a `comfyui` feature and the in-memory generator behind a `mem` feature. No feature is on by default; the port and the workflow loader need none.
- **FR-002**: The crate MUST have a README with a copy-pasteable wiring example that compiles as a doctest, an `llms.md`, an entry in `llms.txt` (and regenerated `llms-full.txt`), a row in the README crate catalogue, and a user guide at `docs/guides/imagegen.md` covering workflow export, placeholders, cancellation and the error codes.
- **FR-003**: ThunderForge's tests for the port, both adapters and the workflow loader MUST come along as the behaviour baseline. Every test dropped or changed MUST be listed with its reason in a test ledger in this spec's directory. Tests of the worker loop and protocol MUST NOT move.
- **FR-004**: No ThunderForge name, type, route or spec reference may appear in the crate.
- **FR-005**: The crate MUST emit `tracing` spans and events with stable names and MUST NOT initialise any subscriber or exporter. No event or span field may carry the prompt, the negative prompt, the backend address or the image bytes.

**Port (US1)**

- **FR-006**: The port MUST offer three operations: describe the generator (adapter name, model label, workflow fingerprint if any), check health, and generate one picture from a request and a cancellation signal.
- **FR-007**: A request MUST carry a description, a negative description, a width, a height, an optional seed, a run label (passed to the backend as its client id where it has one) and a byte cap. A result MUST carry the bytes, a content type and the seed used, if any.
- **FR-008**: Every error MUST have a stable snake_case code from this set: `generator_unreachable`, `workflow_refused`, `out_of_memory`, `bad_output`, `cancelled`, `timeout`, `other`. The error type MUST be non-exhaustive so new variants can be added without a breaking change; a new variant maps to an existing code unless a spec adds one.
- **FR-009**: No error message (or `Display`/`Debug` output) may contain the backend address, any key or credential, or the prompt or negative prompt.
- **FR-010**: The port MUST be usable behind a shared, cloneable, object-safe handle, so a consumer can hold "some generator" chosen at runtime, and that handle MUST implement the workspace's shared health-check contract (`mbr-health`).
- **FR-011**: The crate MUST export a conformance suite, written against the port, that any adapter (including a consumer's own) can run. Both shipped adapters MUST pass it.

**ComfyUI adapter (US2)**

- **FR-012**: The adapter MUST be built from a ComfyUI base address, a loaded workflow and a model label, and MUST use that address (including any path prefix) for health (system stats), submission, history, view, queue, queue deletion and interrupt.
- **FR-013**: Submission MUST send the filled workflow with the run label as client id. Node errors or an error status MUST map to `workflow_refused` with ComfyUI's reason, stripped of the prompt and the address.
- **FR-014**: Waiting for completion MUST poll with a back-off between a minimum and a maximum interval (defaults 1 s and 3 s, configurable), and MUST notice cancellation between polls without waiting for the next one.
- **FR-015**: On cancellation the adapter MUST read the queue. If this run is executing, it MUST send one interrupt. If this run is pending, it MUST delete only this run from the queue and send no interrupt. If the queue cannot be read, it MUST send nothing. In every case the call returns `cancelled`.
- **FR-016**: Fetching the result MUST stream and stop as soon as the next chunk would cross the byte cap, failing with `bad_output`.
- **FR-017**: A run failure whose message reports running out of memory MUST map to `out_of_memory`. Connection failure MUST map to `generator_unreachable`. The adapter's connect and request time limits (defaults 5 s and 120 s, configurable) MUST map to `timeout`.
- **FR-018**: When the request has no seed, the adapter MUST choose one and report it in the result.
- **FR-019**: The adapter MUST verify TLS with the platform's or bundled roots when the address is HTTPS, and MUST NOT pull in a native TLS library.

**Workflow loader (US3)**

- **FR-020**: Loading MUST accept the bytes of an API-format workflow and an optional output node name, and MUST refuse: non-JSON; JSON not in API format (with a hint to export in API format); no `$prompt` placeholder; no save node; several save nodes with no named output node; a named output node that does not exist. Each refusal MUST be a distinct error.
- **FR-021**: Filling MUST replace whole-string placeholder values in the parsed tree: `$prompt` and `$negative_prompt` with strings, `$seed`, `$width` and `$height` with numbers. It MUST NOT build JSON by text substitution, and MUST leave every other value, and any string that only contains a placeholder, untouched.
- **FR-022**: A loaded workflow MUST expose its fingerprint as `sha256:` followed by the lowercase hex SHA-256 of the exact bytes loaded, and the name of its output node.

**In-memory generator (US1)**

- **FR-023**: The in-memory generator MUST return the same fixed, valid PNG for every successful request, honour the byte cap, report the request's seed (or a fixed default seed when none is given), and offer switches for a delay, a failure with a chosen code, out-of-memory and unreachable.
- **FR-024**: A delayed in-memory run MUST return `cancelled` as soon as it is cancelled. Its tests MUST run on a paused or injected clock, with no real sleeps (Constitution IV).

### Key Entities

- **Generate request**: description, negative description, width, height, optional seed, run label, byte cap.
- **Generated image**: bytes, content type, seed used (optional).
- **Generator info**: adapter name, model label, workflow fingerprint (optional).
- **Generate error**: a variant with a stable code and a message free of address, credential and prompt.
- **Workflow**: the parsed API-format tree, its fingerprint and its output node.
- **Placeholder**: one of `$prompt`, `$negative_prompt`, `$seed`, `$width`, `$height`, recognised only as a whole string value.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: ThunderForge can replace its local port, adapters and workflow loader with this crate by a diff that only deletes code and changes imports and the dependency line. Its worker tests pass unchanged against the crate.
- **SC-002**: In the conformance suite, every cancellation (in-memory and fake ComfyUI, running and queued) returns `cancelled` within 100 ms of the cancel signal on the test clock, and the fake ComfyUI records zero interrupts or deletions aimed at any run but the cancelled one.
- **SC-003**: A suite of at least 20 hostile descriptions (quotes, braces, backslashes, newlines, every placeholder name, JSON fragments) fills a fixture workflow with zero changes to the tree's shape.
- **SC-004**: For results from 1 byte under to 1 MiB over the cap, no call ever returns or holds more than the cap.
- **SC-005**: A test that plants a marker prompt and a marker address in every error path finds neither in any error message, `Debug` output or emitted tracing event.
- **SC-006**: The crate's tests pass offline with no GPU, no ComfyUI and no containers, and give the same result on 10 consecutive runs.
- **SC-007**: A developer new to the crate can wire the ComfyUI adapter into a fresh project from the guide alone in under 15 minutes.
- **SC-008**: No new licence, ban or advisory exceptions are needed in the repository's dependency policy.

## Assumptions

- **One crate, adapters behind features** (owner-confirmed 2026-12-17). `mbr-mail` set this shape for a small port with a handful of adapters, and the proposal asks for it. Constitution I names sibling adapter crates as the usual layout; the plan's Complexity Tracking records why one crate is the smaller valid solution here (a single vendor adapter, a few hundred lines, no adapter with heavy dependencies of its own beyond an HTTP client).
- **No default features** (owner-confirmed 2026-12-17). The proposal had `comfyui` on by default; Constitution III requires minimal defaults, so a consumer enables `comfyui` (and `mem` in dev-dependencies) explicitly. ThunderForge's dependency line names the feature.
- **Native async port with an object-safe handle** (owner-confirmed 2026-12-17). The proposal used a boxed-future trait object. Constitution III prefers native async traits with a dyn-compatible wrapper at the `Arc<dyn …>` boundary, as `mbr-mail` does. A consumer that held `Arc<dyn ImageGenerator>` holds the cloneable handle instead; that swap is part of SC-001's import changes.
- **Cancellation signal.** The cancellation token type from the Tokio ecosystem is used, as in the baseline; Tokio is already the workspace's runtime.
- **Error code `other`.** `Busy` and `Protocol` keep mapping to `other`, as in the baseline, so ThunderForge's fail-route codes stay the same.
- **No environment-variable configuration.** The adapter is built from explicit values. The consumer owns where the ComfyUI address and workflow file come from (ThunderForge reads them from its worker's own configuration). A config-from-environment helper can be added later without breaking anything.
- **Workflows.** ThunderForge's shipped workflows stay in ThunderForge. The crate carries small fixture workflows for its own tests only.
- **Other backends.** Only ComfyUI is in scope. Other local or hosted backends (Automatic1111, hosted APIs) are later adapters behind new features, and the port must not assume anything ComfyUI-specific beyond the optional client id.
- **Release.** The crate ships in the release after v0.3.0. ThunderForge swaps its dependency to the first tag that carries it.
