# Generating pictures on your own GPU with mbr-imagegen

`LocalGenerator` runs Z-Image-Turbo inside your process: no Python, no container, no ComfyUI, and no network once the model files are on disk. It implements the same `ImageGenerator` port as the ComfyUI adapter, so code written against the port does not change. `Upscaler` takes a picture to 4K or 8K on the same models.

## 1. What you need

- An NVIDIA GPU with at least 24 GB of memory and compute capability 8.0 or newer (RTX 3090, 4090, A5000 and up). The desktop's own share counts: on a 24 GB card that also drives a display, about 21 GB is left.
- The CUDA toolkit at build time (`nvcc` on `PATH`) and the NVIDIA driver at run time.
- About 32 GB of disk for the model files, plus 11.5 GB for the faster bf16 copy.

## 2. Get the model

The easiest way is the `models` feature: `LocalGenerator::from_store` takes the model from an [`mbr-models`](models.md) store, which is your Hugging Face cache. If the files are already there it checks them and uses them in place; if not it downloads them (about 33 GB) and checks them first.

```rust,ignore
let store = mbr_models::Store::builder().finish()?;
let generator = LocalGenerator::from_store(&store, &mbr_models::Fetch::default())
    .await?
    .build(cancel)
    .await?;
```

You can also download `Tongyi-MAI/Z-Image-Turbo` yourself in its diffusers layout and pass the folder to `LocalGenerator::builder`. The directory needs `transformer/`, `vae/`, `text_encoder/` and `tokenizer/tokenizer.json`. Without `models` the crate never fetches anything.

The published transformer is f32 (23 GB) and takes about 20 s to load. Make a bf16 copy once, which loads in about 8 s and gives the same pictures:

```sh
cargo run --release -p mbr-imagegen --features local --example convert_bf16 -- \
    ~/models/z-image-turbo ~/models/z-image-turbo-bf16
```

The copy converts only the transformer. Everything else is linked on Unix, or copied on other systems. The conversion reads one tensor at a time, so it needs little memory.

To keep the copy in the store as a derived entry, so it is listed, checked and tied to the model it came from, see [Derived copies](models.md#5-derived-copies-adapters-and-assets). Then build with `LocalGenerator::from_installed(store.open(&copy).await?)`.

## 3. Choose the features

| Feature | What it adds | Build cost |
|---|---|---|
| `local` | `LocalGenerator` on the CPU (only practical for tests) | small |
| `local-cuda` | runs it on the GPU | a few minutes |
| `local-flash-attn` | fused attention: about 40 % faster at 1024 px, and lower peak memory | about 45 minutes the first time |
| `upscale` | `Upscaler` | none extra |

```toml
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "vX.Y.Z", features = ["local-flash-attn", "upscale"] }
```

The flash-attention kernels compile once per build directory. Set `CANDLE_FLASH_ATTN_BUILD_DIR` to a fixed path so `cargo clean` and new worktrees reuse them, and `CUDA_COMPUTE_CAP` (for example `86`) to build for your card only.

## 4. Wire it

```rust,no_run
use mbr_imagegen::{CancellationToken, DynImageGenerator, GenerateRequest, ImageGenerator, LocalGenerator};

async fn start() -> Result<DynImageGenerator, Box<dyn std::error::Error>> {
    let local = LocalGenerator::builder("/models/z-image-turbo-bf16")
        .steps(9) // 6 is faster and slightly softer
        .build(CancellationToken::new()) // loads every model; about 8 s
        .await?;
    let generator = DynImageGenerator::new(local);
    let request = GenerateRequest::new("a crowned stag in a misty forest", 1024, 1024, 16 << 20).with_seed(7);
    let image = generator.generate(request, CancellationToken::new()).await?;
    std::fs::write("stag.png", &image.bytes)?;
    Ok(generator)
}
```

Load the generator once at start-up and share it; the models stay on the GPU until the last clone is dropped.

- **Sizes**: both sides must be multiples of 16, between 256 and `max_size` (1280 by default). Anything else is `Invalid("size")`, reported before any GPU work.
- **One job at a time**: a second `generate` while one is running returns `Busy` at once. Queue jobs in your own code.
- **Cancelling**: cancelling the token, or dropping the future, returns `Cancelled` at once. The GPU stops at the next step, at most about a second later at 1024 px, and the generator is `Busy` until then.
- **Seeds**: the same seed, size and description give the same picture.
- **Guidance is off**: the model is distilled to work without it, so `negative_prompt` is ignored.
- **The text encoder**: by default it is loaded for each new description and then freed, which leaves room for the image models on a 24 GB card. The last 32 descriptions' encodings are kept, so repeating one costs nothing. With more memory, `.text_encoder(TextEncoderMode::Resident)` keeps it loaded. With less free (a desktop with a few apps open can hold 3 GB), the generator notices the encoder doesn't fit and loads the two in turn from then on: the same pictures, but each new description also reloads the image model (about 20 s, or 8 s from the bf16 copy).

## 5. Expect these timings

Measured on an RTX 3090 Ti, bf16 weights, flash attention, with the models loaded:

| Size | 6 steps | 9 steps |
|---|---|---|
| 512 | 2.1 s | 3.0 s |
| 768 | 4.7 s | 6.6 s |
| 1024 | 8.3 s | 10.9 s |
| 1280 | 11.8 s | 18.0 s |

Peak GPU memory is about 19 GB, the desktop included. A new description adds the text encoder's load, about 5 s.

## 6. Upscale to 4K or 8K

```rust,no_run
use mbr_imagegen::{CancellationToken, LocalGenerator, RefineStrength, UpscaleRequest};

async fn poster(local: &LocalGenerator, png: bytes::Bytes) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let request = UpscaleRequest::new(png, 4096, 4096, "a crowned stag in a misty forest")
        .refine_prompt("fine fur, wet moss, film grain, sharp detail") // texture, not the subject
        .strength(RefineStrength::Medium);
    let image = local.upscaler().upscale(request, CancellationToken::new()).await?;
    Ok(image.bytes.to_vec())
}
```

Each stage at most doubles the picture (1024 → 2048 → 4096). Within a stage, overlapping 1024-pixel tiles are re-drawn together, so no seams show. 4K takes about 2½ minutes and 8K about 9 minutes, both under 23 GB. The upscaler shares the generator's worker, so it is `Busy` while a picture is being made, and the other way round.

- **Strength**: `Light` mostly smooths. `Medium` (the default) adds texture cleanly. `Strong` can start to distort. Going further than `Strong` grows copies of the subject in tiles that see only part of it.
- **The refine description** is what each tile is drawn towards. Describe texture and style without the subject, or tiles may each try to draw it.
- **Targets**: larger than the input on both sides, multiples of 16, at most 8192, and the same shape as the input (within 1 %).
- 8K adds little detail over 4K; 4K is the useful ceiling.

## 7. Errors

| Error | Code | When |
|---|---|---|
| `Invalid("size")`, `Invalid("upscale target")` | `other` | the size rules above |
| `Busy` | `other` | another job is running on this generator |
| `Cancelled` | `cancelled` | the token was cancelled |
| `OutOfMemory` | `out_of_memory` | the GPU ran out; the next, smaller request works |
| `Unreachable` | `generator_unreachable` | the GPU was lost or the worker stopped; build a new generator |
| `BadOutput` | `bad_output` | the PNG is over `max_bytes`, or the upscale input is not a picture |

`LoadError` from `build` names the missing or broken part (`MissingFile("transformer weights")`), never a path.

## 8. Testing

Code that uses the port is tested with `MemGenerator` (see [imagegen.md](imagegen.md)); no GPU needed. The crate's own GPU tests run by hand:

```sh
MBR_IMAGEGEN_MODEL_DIR=~/models/z-image-turbo-bf16 CANDLE_FLASH_ATTN_BUILD_DIR=~/.cache/candle-fa make test-gpu
```

They print timings and peak memory, and write pictures to `target/imagegen-gpu/`. Add `MBR_IMAGEGEN_GPU_LONG=1` for the 8K run.

Two generators in one process each hold their own models; on a 24 GB card, use one.
