## Purpose
Image generation behind one port, with ComfyUI, sd-server, local-GPU and in-memory adapters. It has a ComfyUI adapter, an adapter for stable-diffusion.cpp's `sd-server` that draws from reference pictures, an in-process Z-Image-Turbo generator for a local NVIDIA GPU (with a tiled 4K/8K upscaler), an API-format workflow loader and an in-memory generator. `ImageGenerator` has `describe()` (adapter, model label, workflow fingerprint), `health()` and `generate(GenerateRequest, CancellationToken) -> GeneratedImage`. A `GenerateRequest` carries the prompt, the negative prompt, the width, the height, an optional seed, a run label (ComfyUI's client id), `max_bytes` and `references` (`with_references`: encoded pictures the prompt calls "image 1", "image 2"…). Only `sd-server` draws from references; `comfyui` and `local` refuse them with `Invalid("references")`, and your own adapter can call `refuse_references()`. A `GeneratedImage` carries the bytes, the content type and `seed_used`. `DynImageGenerator` is the cloneable handle and an `mbr_health::HealthCheck` named `imagegen`; it is `Down` with the error code.

`GenerateError::code()` is one of `generator_unreachable`, `workflow_refused`, `out_of_memory`, `bad_output`, `cancelled`, `timeout` or `other`. Its `Display` and `Debug` never carry the prompt, the negative prompt or the backend address.

Spans: `imagegen.generate` (`imagegen.adapter`, `imagegen.width`, `imagegen.height`, `imagegen.seed`, `imagegen.bytes`, `outcome`), `imagegen.health`, `imagegen.local.load` (`device`, `text_encoder_mode`, `load_ms`) and `imagegen.upscale` (`target_w`, `target_h`, `strength`, `stages`, `outcome`). Events: `imagegen.comfyui.submitted`, `imagegen.comfyui.interrupt`, `imagegen.comfyui.dequeue`, `imagegen.comfyui.cancel_skipped`, `imagegen.sd_server.submitted` (debug: `references`), `imagegen.local.step` (debug: `step`, `steps`, `ms`), `imagegen.local.truncated` (warn: `tokens`, `limit`) and `imagegen.upscale.tile` (debug). The crate initialises no subscriber.

## When not to use
- Do not use it for hosted image APIs or models other than ComfyUI workflows, `sd-server` and Z-Image-Turbo without writing an adapter; implement `ImageGenerator` and run `testkit` against it.
- Do not use `local` on a GPU under 24 GB or a non-NVIDIA GPU; use ComfyUI.
- Do not use it for batches; one request makes one picture.
- Do not expect a reference picture to turn the camera: models such as FLUX.2 klein keep the reference's angle.
- Do not expect it to bound prompt length or queue jobs; the consumer does both.

## Features
- `comfyui`: `ComfyUi::new(base_url, workflow, model_label)` or `ComfyUi::builder(..).poll(min, max).timeouts(connect, request).build()`. The defaults are 1 s growing to 3 s between polls, a 5 s connect limit and a 120 s request limit.
  - Every endpoint (`system_stats`, `prompt`, `history/{id}`, `view`, `queue`, `interrupt`) is resolved under the base URL, so a path prefix is kept.
  - Cancelling reads the queue. It interrupts only if this run is executing, deletes only this run if it is waiting, and does nothing if the queue cannot be read.
  - The result streams and stops as soon as it would cross `max_bytes`.
  - The transport is reqwest with rustls; plain `http://` is allowed to any host.
- `sd-server`: `SdServer::new(base_url, model_label)` or `SdServer::builder(..).sampling("euler", 4, 1.0).poll(..).timeouts(connect, picture).build()`. The defaults suit FLUX.2 klein: 4 steps of `euler`, guidance 1, a poll every 250 ms, 5 s to connect, 10 minutes a picture with queueing. The picture is always a PNG. Its job on the server is cancelled when the caller cancels, times out or drops the call. A full queue is `Busy`.
- `mem`: `MemGenerator::new()` returns `MemGenerator::PNG`, a fixed 1×1 PNG, and reports the request's seed or `DEFAULT_SEED` (42). Switches: `with_delay`, `failing(GenerateError)`, `out_of_memory()`, `unreachable()`. `runs()` counts started runs.
- `testkit`: `run_happy_path`, `cancels_promptly` (within 100 ms), `fails_with(code)`, `health_is_up`, `health_is_down` and the individual checks.
- `local`: `LocalGenerator::builder(model_dir)` with `.steps(9)`, `.max_size(1280)`, `.text_encoder(TextEncoderMode::PerRequest | Resident)`, `.encoding_cache(32)`, `.device(0)`; `.build(cancel).await` loads every model on a worker thread and returns `LoadError` (`MissingFile(part)`, `BadWeights`, `Device`, `Cancelled`). `model_dir` is Z-Image-Turbo in the diffusers layout (`transformer/`, `vae/`, `text_encoder/`, `tokenizer/tokenizer.json`); nothing is downloaded. `describe()` is adapter `local-zimage`, label `z-image-turbo`, fingerprint `sha256:` over the weights' names, sizes and headers.
  - Sizes are multiples of 16 from 256 to `max_size`, else `Invalid("size")`. One job at a time: a concurrent call is `Busy`. Cancelling returns `Cancelled` at once; the GPU stops at its next step and stays busy until then. A seed reproduces its picture. Guidance is off, so `negative_prompt` is ignored. Descriptions over 512 tokens are cut.
  - `convert_to_bf16(src, dst)` writes a copy with a bf16 transformer (loads in about 8 s instead of 20 s), one tensor at a time.
  - With `local` alone it runs on the CPU (tests only). `local-cuda` runs on GPU `device`; `local-flash-attn` adds fused attention.
- `upscale`: `local.upscaler()` (shares the worker; `.max_size(8192)`), `.upscale(UpscaleRequest::new(png, w, h, prompt).refine_prompt(..).strength(RefineStrength::Light | Medium | Strong | EntryStep(n)).seed(..).max_bytes(..), cancel)`. Each stage at most doubles; targets must be larger on both sides, multiples of 16, within 1 % of the input's aspect, else `Invalid("upscale target")`; undecodable input is `BadOutput`.
- `models`: `local::models::z_image_turbo()` (pinned manifest, `Z_IMAGE_TURBO` TOML); `LocalGenerator::from_store(&mbr_models::Store, &Fetch).await -> Result<LocalGeneratorBuilder, ModelsError>` ensures the files and builds over the snapshot; `from_installed(Installed)` builds over any installed entry in the diffusers layout (a derived bf16 copy, say). The builder and generator hold the entry in use; `model_dir()` names the folder.

`workflow::Workflow::load(bytes, output_node)` needs no feature. It refuses non-JSON, the UI format, a workflow with no `"$prompt"` value, and an output node that is missing or ambiguous (several `SaveImage` nodes and none named). `fill()` replaces the whole-string values `"$prompt"`, `"$negative_prompt"`, `"$seed"`, `"$width"` and `"$height"` with typed values in the parsed tree. `fingerprint()` is `sha256:<hex>` of the file. Top-level `_` keys are metadata (`metadata()`) and are never sent to ComfyUI.

## Environment
None at run time. Adapters are built from explicit values; the consumer decides where the ComfyUI address, the workflow file and the model directory come from. Building `local-flash-attn` reads `CANDLE_FLASH_ATTN_BUILD_DIR` (kernel cache) and `CUDA_COMPUTE_CAP`. The crate's own GPU tests read `MBR_IMAGEGEN_MODEL_DIR` and `MBR_IMAGEGEN_GPU_LONG`.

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
