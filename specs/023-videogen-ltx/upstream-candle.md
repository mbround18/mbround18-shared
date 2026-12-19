# Upstream proposals from spec 023

*For the owner to send if they choose. Nothing has been sent.*

## 1. candle: add LTX-Video to `candle-transformers`

### Problem

`candle-transformers` has image diffusion models (Stable Diffusion, FLUX, Z-Image) but no video model. The one public Rust port of LTX-Video, [`candle-video`](https://github.com/FerrisMind/candle-video), depends on a git fork of candle. Its only `unsafe` is `VarBuilder::from_mmaped_safetensors`, and it supports prompt→video only.

### What we have

`mbr-videogen` (spec 023) carries a port of the LTX-Video 0.9.8 2B distilled pieces onto crates.io candle 0.11.1, adapted from `candle-video` c2d209b (Apache-2.0). It's about 2,500 lines:

- the transformer (28 blocks, RoPE over frame time and pixel position, AdaLN-single modulation);
- the causal 3D VAE, encoder and decoder, with spatial and temporal tiled decoding;
- the flow-matching scheduler with `shift_terminal`;
- a T5-XXL encoder read from a quantised GGUF (llama.cpp tensor names).

It builds unchanged on stock candle. Checked against the checkpoint's header, every one of its 941 model tensors is used with the right shape.

### Proposed change

A `candle_transformers::models::ltx_video` module containing the transformer, the VAE, the scheduler and a 0.9.8 config, plus an example like `candle-examples/examples/ltx-video`. Two things go beyond `candle-video`:

- **Per-token timesteps.** `forward` accepts the timestep as `[B]` or `[B, N]` (one per latent token), feeding the time embedding, every block's shift, scale and gate, and the final modulation. Image→video needs it: the conditioning frame's tokens run at timestep 0 while the rest are denoised, as in Lightricks' reference conditioning pipeline and diffusers' `LTXConditionPipeline`. With a `[B]` timestep the output is identical to the existing path (tested within 1e-5).
- **Encoder mid block.** `candle-video` builds `layers_per_block[-1] − 1` resnets in the encoder's mid block. diffusers and the 0.9.8 checkpoint have `layers_per_block[-1]`. Nothing in the spike exercised the encoder, so the shortfall went unnoticed.

Two more points for review:

- **Temporal tiling.** diffusers drops each later chunk's *last* decoded frame. Our port drops its *first*, because a chunk's first latent decodes to the frame the previous chunk already wrote. This only matters for clips longer than one chunk.
- **Attention.** It runs in 1024-query chunks to bound memory, with no flash-attn path yet. A flash-attn path, like Z-Image's, is a natural follow-up.

### Measured effect

RTX 3090 Ti, 2B distilled, 7 steps, bf16. From the spike, run with `candle-video` and flash attention:

| Clip | Generate | Peak VRAM |
|---|---|---|
| 97 frames, 768 × 512 | 11.6 s | 15.8 GB |
| 49 frames, 768 × 512 | 6.1 s | 13.2 GB |
| 97 frames, 1216 × 704 | 25.5 s | 21.0 GB |

The port's own numbers are in `test-ledger.md`.

## 2. `rusty_h264`: empty first output in constant-QP mode

With `bitrate = 0` (constant QP) and the default mb-tree lookahead, `Encoder::encode` returns an empty `Vec` for the first frames while the lookahead fills. `encode`'s docs say so ("may return EMPTY bytes — call `flush`"). But a caller feeding each result straight to a muxer, as the README's example suggests, fails: `muxide` rejects an empty frame with `EmptyVideoFrame { frame_index: 0 }`.

A later call can also return several access units back to back, which the caller must split before muxing.

Either would help:

- an example that skips empty outputs and splits concatenated access units; or
- an `encode_access_units` that returns `Vec<Vec<u8>>`, one per picture, with its keyframe flag.

`mbr-videogen` uses average-bitrate mode, which avoids the lookahead, and splits outputs at NAL boundaries all the same (`src/local/encode.rs`).
