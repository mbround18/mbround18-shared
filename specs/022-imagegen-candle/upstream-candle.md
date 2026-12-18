# Upstream proposal for candle: skip all-ones attention masks in Z-Image

*For the owner to send to huggingface/candle if they choose. Nothing has been sent.*

## Problem

`candle_transformers::models::z_image::transformer::ZImageTransformer2DModel::forward` always builds attention masks and passes `Some(mask)` to every layer:

- the noise refiner gets `Some(x_attn_mask)`, built by `Tensor::ones`;
- the context refiner gets `Some(cap_attn_mask)`;
- the main layers get `Some(unified_attn_mask)`.

`ZImageAttention::attention_cuda` falls back to the plain (unfused) path whenever a mask is present ("flash_attn does not directly support custom mask"). So, with the `flash-attn` feature on, flash attention is never used for a single unpadded prompt, which is the common case.

## Proposed change

Check once per forward pass whether the caption mask has any padding. When it has none, pass `None` instead of the masks: an all-ones mask is a no-op. The image mask is all ones by construction, so the noise refiner never needs one.

```rust
let cap_has_padding = cap_attn_mask.min_all()?.to_scalar::<u8>()? == 0;
// noise refiner: None
// context refiner / main layers: if cap_has_padding { Some(..) } else { None }
```

## Measured effect

RTX 3090 Ti, Z-Image-Turbo, bf16, 1024 × 1024, 9 steps, guidance off.

| Setup | Time to generate |
|---|---|
| Upstream, with the mask (plain attention) | 19.4 s |
| Mask skipped, plain attention (adding a 1 × N mask costs a broadcast add per layer) | 15.1 s |
| Mask skipped, `flash-attn` | 8.3 s |

The images were visually identical.
