# Contract: mbr-imagegen

```rust
pub use tokio_util::sync::CancellationToken;

pub trait ImageGenerator: Send + Sync {
    fn describe(&self) -> GeneratorInfo;
    fn health(&self) -> impl Future<Output = Result<(), GenerateError>> + Send;
    fn generate(&self, req: GenerateRequest, cancel: CancellationToken)
        -> impl Future<Output = Result<GeneratedImage, GenerateError>> + Send;
}

#[derive(Clone)] pub struct DynImageGenerator; // ::new(g), ::from_arc(arc); impl ImageGenerator + mbr_health::HealthCheck ("imagegen")

pub mod workflow { pub struct Workflow; pub struct Fill<'a>; pub enum Placeholder; pub enum WorkflowError; }

#[cfg(feature = "comfyui")] pub struct ComfyUi;      // ::new(Url, Workflow, label), with_poll, with_timeouts
#[cfg(feature = "mem")]     pub struct MemGenerator; // ::new(), with_delay, with_model_label, failing, out_of_memory, unreachable, runs; PNG, DEFAULT_SEED
#[cfg(feature = "testkit")] pub mod testkit;         // conformance checks, see below

pub fn sha256_fingerprint(bytes: &[u8]) -> String;  // "sha256:<hex>"
```

## ComfyUI endpoints

All are resolved against the base URL, which is normalised to end in `/` so a path prefix is kept.

| Step | Request | Outcome mapping |
|---|---|---|
| health | `GET system_stats` (2 s) | non-2xx or transport error → `generator_unreachable` |
| submit | `POST prompt {"prompt": <filled>, "client_id": <run_label>}` | non-2xx or non-empty `node_errors` → `workflow_refused` (redacted reason, `nodes a, b`) |
| wait | `GET history/{id}`, every `poll_min` growing ×1.5 to `poll_max` | `status_str: "error"`: an out-of-memory message → `out_of_memory`, else `workflow_refused`; completed without an image → `bad_output` |
| fetch | `GET view?filename=&subfolder=&type=` | non-2xx, non-`image/*` or over the cap → `bad_output` |
| cancel | `GET queue`, then `POST interrupt` (running) or `POST queue {"delete":[id]}` (pending), or nothing (unreadable or absent) | always `cancelled` |

Transport errors: a timeout → `timeout`, connection refused → `generator_unreachable`, anything else → `other`.

## Conformance (`testkit`)

Each check is an `async fn` that panics with a message naming the check:

- `generates_within_cap(&G)` and `reports_the_seed(&G)`
- `refuses_a_cap_below_the_picture(&G)` and `rejects_zero_sizes(&G)`
- `cancels_before_start(&G)` and `cancels_promptly(&G)`, the latter for a generator that never finishes
- `fails_with(&G, code)` and `health_is_up(&G)` / `health_is_down(&G)`
- `run_happy_path(&G)`, which runs every check a working generator must pass

## Tracing

The span names and fields are in research R11. The adapters never initialise a subscriber.
