## Purpose
Image-generation port with a ComfyUI adapter, an API-format workflow loader and an in-memory generator. `ImageGenerator` has `describe()` (adapter, model label, workflow fingerprint), `health()` and `generate(GenerateRequest, CancellationToken) -> GeneratedImage`. A `GenerateRequest` carries the prompt, the negative prompt, the width, the height, an optional seed, a run label (ComfyUI's client id) and `max_bytes`. A `GeneratedImage` carries the bytes, the content type and `seed_used`. `DynImageGenerator` is the cloneable handle and an `mbr_health::HealthCheck` named `imagegen`; it is `Down` with the error code.

`GenerateError::code()` is one of `generator_unreachable`, `workflow_refused`, `out_of_memory`, `bad_output`, `cancelled`, `timeout` or `other`. Its `Display` and `Debug` never carry the prompt, the negative prompt or the backend address.

Spans: `imagegen.generate` (`imagegen.adapter`, `imagegen.width`, `imagegen.height`, `imagegen.seed`, `imagegen.bytes`, `outcome`) and `imagegen.health`. Events: `imagegen.comfyui.submitted`, `imagegen.comfyui.interrupt`, `imagegen.comfyui.dequeue` and `imagegen.comfyui.cancel_skipped`. The crate initialises no subscriber.

## When not to use
- Do not use it for hosted image APIs or backends other than ComfyUI without writing an adapter; implement `ImageGenerator` and run `testkit` against it.
- Do not use it for batches, upscaling or editing; one request makes one picture.
- Do not expect it to bound prompt length or queue jobs; the consumer does both.

## Features
- `comfyui`: `ComfyUi::new(base_url, workflow, model_label)` or `ComfyUi::builder(..).poll(min, max).timeouts(connect, request).build()`. The defaults are 1 s growing to 3 s between polls, a 5 s connect limit and a 120 s request limit.
  - Every endpoint (`system_stats`, `prompt`, `history/{id}`, `view`, `queue`, `interrupt`) is resolved under the base URL, so a path prefix is kept.
  - Cancelling reads the queue. It interrupts only if this run is executing, deletes only this run if it is waiting, and does nothing if the queue cannot be read.
  - The result streams and stops as soon as it would cross `max_bytes`.
  - The transport is reqwest with rustls; plain `http://` is allowed to any host.
- `mem`: `MemGenerator::new()` returns `MemGenerator::PNG`, a fixed 1×1 PNG, and reports the request's seed or `DEFAULT_SEED` (42). Switches: `with_delay`, `failing(GenerateError)`, `out_of_memory()`, `unreachable()`. `runs()` counts started runs.
- `testkit`: `run_happy_path`, `cancels_promptly` (within 100 ms), `fails_with(code)`, `health_is_up`, `health_is_down` and the individual checks.

`workflow::Workflow::load(bytes, output_node)` needs no feature. It refuses non-JSON, the UI format, a workflow with no `"$prompt"` value, and an output node that is missing or ambiguous (several `SaveImage` nodes and none named). `fill()` replaces the whole-string values `"$prompt"`, `"$negative_prompt"`, `"$seed"`, `"$width"` and `"$height"` with typed values in the parsed tree. `fingerprint()` is `sha256:<hex>` of the file. Top-level `_` keys are metadata (`metadata()`) and are never sent to ComfyUI.

## Environment
None. The adapter is built from explicit values; the consumer decides where the ComfyUI address and the workflow file come from.

## Wiring example
```rust,no_run
use mbr_imagegen::workflow::Workflow;
use mbr_imagegen::{CancellationToken, ComfyUi, DynImageGenerator, GenerateRequest, ImageGenerator};

async fn run_one(job_id: &str, prompt: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let workflow = Workflow::load(&std::fs::read("workflow.api.json")?, None)?; // once at start-up
    let generator = DynImageGenerator::new(ComfyUi::new(
        "http://127.0.0.1:8188".parse()?,
        workflow,
        "FLUX.1 [schnell] fp8",
    )?);
    generator.health().await?; // or register generator.clone() with mbr-health
    let cancel = CancellationToken::new(); // keep a clone to stop this job
    let request = GenerateRequest::new(prompt, 832, 1216, 8 << 20).with_run_label(job_id);
    let image = generator.generate(request, cancel).await?; // Err(e) => report e.code()
    Ok(image.bytes.to_vec())
}
```

## Test adapter
`MemGenerator` (feature `mem`) needs no GPU and no network: `MemGenerator::new().with_delay(Duration::from_secs(60))` lets you test cancellation on `#[tokio::test(start_paused = true)]`, and `.failing(GenerateError::Refused("x".into()))` tests a failure path. For your own adapter, run `testkit::run_happy_path(&adapter)` and the targeted checks (feature `testkit`).
