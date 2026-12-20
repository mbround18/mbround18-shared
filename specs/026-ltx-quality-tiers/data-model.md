# Data model: LTX quality tiers

## VideoTier (core, `types.rs`)

A quality level chosen by the caller. It is `#[non_exhaustive]` and `Copy`, and it derives `Debug`, `PartialEq`, `Eq` and `Hash`.

| Value | Meaning | `local` maps it to |
|---|---|---|
| `Draft` | Fastest. Faithful to a final only when anchored on a still | the 2B, 7 steps |
| `Preview` | Predicts its own final, at lower cost | the 13B, `PREVIEW_STEPS` steps (R6) |
| `Final` | Best quality | the 13B, 7 steps |

It also has:
- `as_str()`: `"draft"`, `"preview"` or `"final"`, for traces and docs;
- `FromStr` for configuration, which rejects unknown names.

## Changes to existing types

| Type | New field | Rule |
|---|---|---|
| `VideoRequest` | `tier: Option<VideoTier>`, set with `with_tier(t)` | `None` means the generator's default tier. Not checked by `validate()`, since every adapter accepts any tier or ignores it. |
| `GeneratedClip` | `tier: Option<VideoTier>`, `model: String` | The tier and model that actually rendered this clip: `None` and `"mem"`, or `"..."`, for an adapter without tiers. |
| `VideoGeneratorInfo` | `tier: Option<VideoTier>` | The default tier. `model`, `licence` and `fingerprint` describe that tier's model. |

## Variant (local, `local/variant.rs`, crate-private)

| Field | 2B | 13B |
|---|---|---|
| model name | `ltx-video-0.9.8-2b-distilled` | `ltx-video-0.9.8-13b-distilled` |
| file | `ltxv-2b-0.9.8-distilled.safetensors` | `ltxv-13b-0.9.8-distilled-fp8.safetensors` |
| licence | LTXV Open Weights License 0.X | the same |
| preset | `ltxv_098_2b_distilled()` | `ltxv_098_13b_distilled()` |
| decode tiling | (24, 4, 12, 8) | (12, 2, 4, 3) |
| weight storage | bf16 | fp8 linear weights as bytes; the rest bf16 |
| missing-file label | `"transformer weights"` | `"13B transformer weights"` |

`resolve(tier) -> (Variant, steps)` gives:
- Draft → (2B, 7);
- Preview → (13B, `PREVIEW_STEPS`);
- Final → (13B, 7).

A builder `.steps(n)` overrides the step count for Draft and Final only, so a preview stays cheaper than a final.

## State: the worker's loaded variant

```text
(nothing on the GPU) --job for tier T--> load variant(T) --> Loaded(V)
Loaded(V) --job for tier with same V--> run
Loaded(V) --job for tier with other W--> release V, load W --> Loaded(W) --> run
Loaded(V) --GpuLock released / release()--> (nothing on the GPU)  [T5 stays]
```

A failed switch, because a file is missing or the card is out of memory, leaves nothing on the GPU and returns the job's error. The next job tries again.
