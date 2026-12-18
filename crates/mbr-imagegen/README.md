# mbr-imagegen

One picture for a description at a size, behind one port: a ComfyUI adapter, an API-format workflow loader and an in-memory generator for tests.

```toml
[dependencies]
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.3.0", features = ["comfyui"] }

[dev-dependencies]
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.3.0", features = ["mem", "testkit"] }
```

Guide: [`docs/guides/imagegen.md`](../../docs/guides/imagegen.md).

## Purpose

`ImageGenerator` is the port: `describe()`, `health()` and `generate(request, cancel)`. `DynImageGenerator` is the cloneable handle for app state and an `mbr-health` check. The ComfyUI adapter drives a person's own ComfyUI. Cancelling stops only its own run, so the person's other ComfyUI work is never touched. Errors carry a stable code and never the prompt or the address.

## When not to use

- Hosted image APIs or other local backends: only ComfyUI is shipped. Implement `ImageGenerator` yourself and run `testkit` against it.
- Batches, upscaling or image editing: one request makes one picture.
- Job queues and worker loops: those belong to the consumer.

## Features

| Feature | Adds |
|---|---|
| `comfyui` | `ComfyUi` and `ComfyUiBuilder` over reqwest with rustls (aws-lc-rs) |
| `mem` | `MemGenerator`: a fixed 1×1 PNG, with delay, failure, out-of-memory and unreachable switches |
| `testkit` | `testkit`: the conformance checks every adapter must pass |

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
