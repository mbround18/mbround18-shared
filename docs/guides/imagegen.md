# Generating pictures with mbr-imagegen

`mbr-imagegen` makes one picture from a description on a person's own GPU, through a ComfyUI running on their machine or their network. This guide covers preparing a workflow, wiring the adapter, cancelling runs and the error codes. Crate reference: [`crates/mbr-imagegen/llms.md`](../../crates/mbr-imagegen/llms.md).

## 1. Export a workflow in API format

1. Build and test the workflow in ComfyUI until one run gives the picture you want.
2. Turn on **Settings → Enable Dev mode Options** if **Save (API Format)** is not in the menu.
3. Click **Save (API Format)**. The file is an object of numbered nodes, each with `class_type` and `inputs`. A file with `"nodes"` and `"links"` arrays is the UI format, and loading refuses it with a hint to re-export.

## 2. Mark the values a request fills

Edit the exported file and replace each value a request should set with a placeholder string. The whole value must be the placeholder:

| Placeholder | Filled with | Typical node and input |
|---|---|---|
| `"$prompt"` (required) | the description, as a string | `CLIPTextEncode.text` (positive) |
| `"$negative_prompt"` | what to leave out, as a string | `CLIPTextEncode.text` (negative) |
| `"$seed"` | a number | `KSampler.seed` or `RandomNoise.noise_seed` |
| `"$width"`, `"$height"` | numbers | `EmptyLatentImage.width` / `.height` |

```json
"6": {"class_type": "CLIPTextEncode", "inputs": {"text": "$prompt", "clip": ["4", 1]}},
"3": {"class_type": "KSampler", "inputs": {"seed": "$seed", "steps": 4}}
```

- `"a $prompt here"` is not a placeholder; it is sent unchanged.
- Placeholders are replaced in the parsed JSON tree, so a description full of quotes, braces or the text `$seed` stays one string and cannot change the workflow.
- The optional placeholders can be left out. A workflow without `$seed` reports no seed.

**The output node.** The result comes from the workflow's one `SaveImage` node. If it has none, or several, pass the node's id as `output_node` when loading.

**Metadata.** Top-level keys starting with `_` (for example `"_myapp": {...}`) are kept for your code (`Workflow::metadata()`) and never sent to ComfyUI.

**Fingerprint.** Every loaded workflow has a fingerprint, `sha256:<hex>` of the file's bytes. `describe()` reports it, so you can record which workflow drew each picture.

## 3. Wire the adapter

```toml
mbr-imagegen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["comfyui"] }
```

Build the generator once at start-up and keep the `DynImageGenerator` in your app state. The full example is in the crate README.

- **Address.** `http://127.0.0.1:8188` is ComfyUI's default. A reverse-proxy prefix such as `https://gpu-box/comfy` is kept for every endpoint. Plain HTTP to a LAN address is allowed, because ComfyUI takes no credential and the adapter sends none.
- **Time limits.** `ComfyUi::builder(..).timeouts(connect, request)` sets the connect limit (default 5 s) and the limit for each request (default 120 s). `.poll(min, max)` sets how often the run's progress is checked (default every 1 s, slowing to every 3 s).
- **Byte cap.** Each request carries `max_bytes`. The picture streams in and is refused as soon as it would cross the cap; more than the cap is never held in memory.
- **Health.** Register `generator.clone()` with `mbr-health`. Readiness turns `Down` with `generator_unreachable` when ComfyUI does not answer.

## 4. Cancelling

Keep a clone of the `CancellationToken` you pass to `generate` and call `cancel()` to stop the run. The call returns `cancelled` promptly, and the adapter touches only its own run:

| Where the run is | What the adapter does |
|---|---|
| not yet submitted | sends nothing |
| executing | sends one `interrupt` |
| waiting in the queue | removes only this run from the queue |
| queue cannot be read, or the run is not in it | sends nothing, because it cannot prove which run is executing |

Anything else in the person's ComfyUI is left alone. Each request's run label is sent as ComfyUI's `client_id`, so use your job id.

## 5. Error codes

| Code | Meaning | Usual fix |
|---|---|---|
| `generator_unreachable` | nothing answered at the address | start ComfyUI, check the address |
| `workflow_refused` | ComfyUI rejected the workflow or the run failed in a node | open the workflow in ComfyUI; a model or node is missing |
| `out_of_memory` | the GPU ran out of memory | smaller size, a lighter model, or close other GPU work |
| `bad_output` | no picture, not an image, or larger than `max_bytes` | check the output node; raise the cap |
| `cancelled` | the caller cancelled | none |
| `timeout` | a connect or request time limit passed | raise the limits, check the network |
| `other` | a zero width, height or byte cap, a busy or unexpected answer | read the message |

Messages are safe to log and to show. The prompt, the negative prompt and the ComfyUI address are replaced with `[redacted]`, and messages are cut to 200 characters.

## 6. Testing your code

Enable `mem` and `testkit` in `dev-dependencies`. `MemGenerator` returns a fixed PNG, and can be told to be slow, fail with a chosen error, run out of memory or be unreachable. With `#[tokio::test(start_paused = true)]`, a delay of minutes costs nothing.

If you write your own adapter, run `testkit::run_happy_path`, `testkit::cancels_promptly` and `testkit::fails_with` against it.

## Drawing from reference pictures

The `sd-server` feature talks to the HTTP server of [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp), with a model that reads reference pictures such as FLUX.2 [klein]. Give the pictures with `GenerateRequest::with_references` and name them in the prompt by position: "the kobold from image 1 in the room from image 2".

- The subject, the room and the style carry over; so does the **camera angle**. For another angle, paint a new picture from words.
- A border or a signature in a reference is copied too. Crop it first.
- `comfyui` and `local` refuse a request that has references, so none is silently ignored.
- `apps/playground` runs such a server with `make playground-image`.
