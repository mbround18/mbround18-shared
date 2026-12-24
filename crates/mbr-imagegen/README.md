# mbr-imagegen

One picture for a description at a size, behind one port: a ComfyUI adapter, a stable-diffusion.cpp `sd-server` adapter that draws from reference pictures, an in-process Z-Image-Turbo generator for a local NVIDIA GPU with a 4K/8K upscaler, an API-format workflow loader and an in-memory generator for tests.

```toml
[dependencies]
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["comfyui"] }

[dev-dependencies]
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["mem", "testkit"] }
```

Guides: [`docs/guides/imagegen.md`](../../docs/guides/imagegen.md) (the port and ComfyUI) and [`docs/guides/imagegen-local.md`](../../docs/guides/imagegen-local.md) (your own GPU).

## Purpose

`ImageGenerator` is the port: `describe()`, `health()` and `generate(request, cancel)`. `DynImageGenerator` is the cloneable handle for app state and an `mbr-health` check. The ComfyUI adapter drives a person's own ComfyUI. Cancelling stops only its own run, so the person's other ComfyUI work is never touched. Errors carry a stable code and never the prompt or the address.

## When not to use

- Hosted image APIs or other models: ComfyUI, `sd-server` and local Z-Image-Turbo are shipped. Implement `ImageGenerator` yourself and run `testkit` against it.
- GPUs under 24 GB, or not NVIDIA, for `local`: use ComfyUI.
- Batches: one request makes one picture.
- Job queues and worker loops: those belong to the consumer.

## Features

| Feature | Adds |
|---|---|
| `comfyui` | `ComfyUi` and `ComfyUiBuilder` over reqwest with rustls (aws-lc-rs) |
| `sd-server` | `SdServer`: a running `sd-server`, with reference pictures |
| `mem` | `MemGenerator`: a fixed 1×1 PNG, with delay, failure, out-of-memory and unreachable switches |
| `testkit` | `testkit`: the conformance checks every adapter must pass |
| `local` | `LocalGenerator`: Z-Image-Turbo in-process (CPU build; tests only), `convert_to_bf16` |
| `local-cuda` | `local` on an NVIDIA GPU (needs the CUDA toolkit to build) |
| `local-flash-attn` | fused attention for `local-cuda`: about 40 % faster; the first build takes about 45 minutes |
| `upscale` | `Upscaler`: tiled upscale-and-refine to 4K or 8K on a `LocalGenerator`'s models |
| `models` | `LocalGenerator::from_store` and `from_installed`: the model from an `mbr-models` store, downloaded on first use, with its pinned manifest |

None is on by default. The port and `workflow::Workflow` need no feature.

## Wiring example

```rust,no_run
use mbr_imagegen::workflow::Workflow;
use mbr_imagegen::{CancellationToken, ComfyUi, DynImageGenerator, GenerateRequest, ImageGenerator};

async fn draw() -> Result<(), Box<dyn std::error::Error>> {
    // Once at start-up. The workflow is exported with "Save (API Format)" and has a "$prompt" value.
    let workflow = Workflow::load(&std::fs::read("flux-schnell.api.json")?, None)?;
    let comfy = ComfyUi::new("http://127.0.0.1:8188".parse()?, workflow, "FLUX.1 [schnell] fp8")?;
    let generator = DynImageGenerator::new(comfy); // clone into handlers; register with mbr-health

    let request = GenerateRequest::new("a crowned stag in a misty forest", 832, 1216, 8 << 20)
        .with_negative_prompt("blurry")
        .with_run_label("job-42");
    let cancel = CancellationToken::new(); // cancel() stops only this run
    match generator.generate(request, cancel).await {
        Ok(image) => std::fs::write("stag.png", &image.bytes)?,
        Err(e) => eprintln!("not drawn: {} ({e})", e.code()), // stable code, no prompt in the text
    }
    Ok(())
}
```

## Reference pictures

```rust,no_run
use mbr_imagegen::{CancellationToken, GenerateRequest, ImageGenerator, SdServer};

async fn same_kobold(kobold: Vec<u8>, house: Vec<u8>) -> Result<(), Box<dyn std::error::Error>> {
    let server = SdServer::new("http://127.0.0.1:1234".parse()?, "FLUX.2 [klein] 4B")?;
    let request = GenerateRequest::new(
        "The kobold from image 1 drinks tea in the room from image 2.", 1152, 768, 16 << 20,
    )
    .with_references([kobold.into(), house.into()]);
    let image = server.generate(request, CancellationToken::new()).await?;
    std::fs::write("tea.png", &image.bytes)?;
    Ok(())
}
```

The model keeps the character, the room and the camera angle of its references. For another angle of a room, paint it from words.

## Local GPU

```rust,no_run
use mbr_imagegen::{CancellationToken, GenerateRequest, ImageGenerator, LocalGenerator, UpscaleRequest};

async fn local() -> Result<(), Box<dyn std::error::Error>> {
    // Once at start-up: loads Z-Image-Turbo (about 8 s from the bf16 copy).
    let local = LocalGenerator::builder("/models/z-image-turbo-bf16").build(CancellationToken::new()).await?;
    let request = GenerateRequest::new("a crowned stag in a misty forest", 1024, 1024, 16 << 20);
    let image = local.generate(request, CancellationToken::new()).await?; // about 11 s on an RTX 3090 Ti
    let poster = UpscaleRequest::new(image.bytes, 4096, 4096, "a crowned stag in a misty forest")
        .refine_prompt("fine fur, wet moss, film grain");
    let big = local.upscaler().upscale(poster, CancellationToken::new()).await?; // about 2½ min
    std::fs::write("stag-4k.png", &big.bytes)?;
    Ok(())
}
```

## Testing

```rust,no_run
use std::time::Duration;
use mbr_imagegen::{CancellationToken, GenerateError, GenerateRequest, ImageGenerator, MemGenerator, testkit};

async fn worker_handles_out_of_memory() {
    let generator = MemGenerator::new().out_of_memory(); // or .with_delay(..), .unreachable()
    let request = GenerateRequest::new("x", 64, 64, 1 << 20);
    let result = generator.generate(request, CancellationToken::new()).await;
    assert_eq!(result, Err(GenerateError::OutOfMemory));

    // Your own adapter: run the same checks the shipped ones pass.
    testkit::run_happy_path(&MemGenerator::new()).await;
    testkit::cancels_promptly(&MemGenerator::new().with_delay(Duration::MAX)).await;
}
```
