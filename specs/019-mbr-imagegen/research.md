# Research: mbr-imagegen

The baseline is ThunderForgeVTT `crates/thunderforge-imagegen` at `bf0234b1` (spec 116). Each decision below records where this crate departs from it.

## R1. Port shape

- **Decision**: `ImageGenerator` with `describe()`, `health()` and `generate(req, cancel)`; the async methods return `impl Future + Send`. `ImageGeneratorDyn` is the boxed, object-safe mirror with a blanket impl. `DynImageGenerator(Arc<dyn ImageGeneratorDyn>)` is cloneable, implements `ImageGenerator`, and implements `mbr_health::HealthCheck` under the name `imagegen`.
- **Rationale**: Owner-confirmed; the same shape as `mbr-mail`. `health()` is already part of the port, so unlike `DynMailer` the handle needs no separate `HealthCheck` bound on the adapter.
- **Alternatives**: The baseline's `#[async_trait]` trait object was rejected because Constitution III prefers native async traits.

## R2. Errors and codes

- **Decision**: `GenerateError` keeps the baseline variants (`Unreachable`, `Busy`, `Refused`, `OutOfMemory`, `Timeout`, `Cancelled`, `BadOutput`, `Protocol`) and adds `Invalid(&'static str)` for a zero width, height or byte cap. `code()` returns the FR-008 set; `Busy`, `Protocol` and `Invalid` map to `other`. The enum is `#[non_exhaustive]`, `Clone + PartialEq + Eq`.
- **Rationale**: ThunderForge's fail-route codes stay the same (spec Assumptions). `Invalid` names the field and nothing else, so it cannot leak.
- **Redaction**: Free-text reasons (`Refused`, `BadOutput`, `Protocol`) are built through `redact(reason, &[prompt, negative_prompt, address])`. It replaces each non-empty secret with `[redacted]` and cuts the result to 200 characters, the baseline's `FAIL_MESSAGE_MAX_CHARS`. ComfyUI's validation messages can echo input values, and the baseline only bounded them.

## R3. Request validation

- **Decision**: `GenerateRequest::validate()` refuses a zero width, height or `max_bytes` with `Invalid("width" | "height" | "max_bytes")`. Both adapters call it before doing anything else.
- **Rationale**: Edge case in the spec: rejected before anything reaches a backend.

## R4. Workflow metadata replaces `_thunderforge`

- **Decision**: A top-level entry whose key starts with `_` is metadata, not a node. It is removed from the tree before validation and filling, and exposed read-only through `Workflow::metadata()`. Every other top-level entry must be an object with a string `class_type` and an `inputs` object.
- **Rationale**: FR-004 bans ThunderForge names. ThunderForge's spec 116 statement (`"_thunderforge": {"negativePrompt": …}`) keeps working: ThunderForge reads it from `metadata()` and maps it to its own type. Because ComfyUI node ids never start with `_`, a consumer gets a generic place for its own annotations.
- **Alternatives**: Dropping unknown keys silently would accept a mistyped node. Rejecting `_` keys would break ThunderForge's shipped workflows (SC-001).

## R5. Optional `$seed`

- **Decision**: `Workflow::has(Placeholder::Seed)` decides the reported seed. The ComfyUI adapter reports `seed_used: None` when the workflow has no `$seed`. Otherwise it reports the request's seed, or one it picked.
- **Rationale**: Spec edge case. The baseline always reported a seed, even one the workflow never used.

## R6. Cancellation in the ComfyUI adapter

- **Decision**: Check the token before submitting and return `Cancelled` without a request. After submitting, `select!` the token against every poll pause and the result fetch. On cancel, `GET /queue`:
  - this run is in `queue_running`: send one `POST /interrupt`;
  - this run is in `queue_pending`: send `POST /queue {"delete":[id]}`;
  - the queue is unreadable, or this run is in neither list: send nothing.

  The adapter returns `Cancelled` in every case.
- **Rationale**: FR-015. The baseline sent a delete whenever the run was not visibly running, including when the queue could not be read.

## R7. Byte cap and content type

- **Decision**: Refuse a `Content-Length` larger than the cap before reading anything. Then stream the body with `Response::chunk()` and refuse the first chunk that would cross the cap, before it is buffered. Refuse a non-`image/*` content type.
- **Rationale**: FR-016 and SC-004: the buffer never exceeds the cap.

## R8. Configuration

- **Decision**: `ComfyUi::new(base: Url, workflow, model_label)`, with `with_poll(min, max)` and `with_timeouts(connect, request)`; defaults are 1 s/3 s and 5 s/120 s. Health uses a 2 s request limit. `new` normalises the base path to end in `/`, so `http://host/comfy` keeps `/comfy`. No env-var builder.
- **Rationale**: Spec Assumptions (no env config). Constitution II asks for a builder; the adapter has three required values and no secrets, so a constructor plus `with_*` methods is that builder.

## R9. TLS and crypto provider

- **Decision**: Workspace `reqwest` (`rustls`, no native TLS). On first construction, install the aws-lc-rs rustls provider if none is installed, as `mbr-mail` does.
- **Rationale**: FR-019. Plain HTTP to any host is allowed, because ComfyUI on a LAN carries no credential (spec edge case).

## R10. In-memory generator

- **Decision**: An embedded, fixed 1×1 PNG (`MemGenerator::PNG`), so there is no `image` dependency. `DEFAULT_SEED = 42` when the request has none. Switches: `with_delay`, `failing(error)`, `out_of_memory()`, `unreachable()`. `unreachable()` fails `health()` and `generate()`. `runs()` counts started runs. The delay `select!`s against the token, with cancellation checked first.
- **Rationale**: FR-023. The baseline painted a seed-coloured PNG at a quarter of the requested size with the `image` crate, and picked a random seed. The spec asks for one fixed picture and a fixed default seed, which also keeps tests byte-for-byte deterministic.

## R11. Telemetry

- **Decision**: `generate` runs inside a span `imagegen.generate`, with fields:
  - `imagegen.adapter`, `imagegen.width`, `imagegen.height`;
  - `imagegen.seed` (recorded once chosen), `imagegen.bytes` (the result's length);
  - `outcome`: `ok` or the error code.

  `health` runs inside `imagegen.health` with `imagegen.adapter` and `outcome`. The ComfyUI adapter emits debug events `imagegen.comfyui.submitted` (with ComfyUI's prompt id), `imagegen.comfyui.interrupt`, `imagegen.comfyui.dequeue` and `imagegen.comfyui.cancel_skipped`. There are no prompt, address or byte-content fields anywhere.
- **Rationale**: FR-005 and Constitution V.
