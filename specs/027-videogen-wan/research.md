# Research: Wan 2.2 adapter

Decisions R1–R10 for [plan.md](plan.md). Model facts come from the files spike 025 downloaded and verified (`~/development/spikes/025/models/wan22-ti2v-5b`, hashes in the ledger's `wan-lfs.sha256`), read on 2026-12-21.

## What the official files are

| File | Format | Contents |
|---|---|---|
| `diffusion_pytorch_model-0000{1,2,3}-of-00003.safetensors` + index | safetensors, **F32** (825 tensors, 20.0 GB) | the DiT: `dim` 3072, `ffn_dim` 14336, 24 heads, 30 layers, `in_dim`/`out_dim` 48, `freq_dim` 256, `text_len` 512, `eps` 1e-6 (`config.json`) |
| `models_t5_umt5-xxl-enc-bf16.pth` | PyTorch zip (pickle), bf16, 11.4 GB | the umT5-XXL encoder |
| `Wan2.2_VAE.pth` | PyTorch zip (pickle), 2.8 GB | the Wan 2.2 VAE (48 latent channels, 16 × 16 spatial, 4× temporal) |
| `google/umt5-xxl/tokenizer.json` | tokenizers JSON | the umT5 tokenizer |

DiT block tensors: `self_attn.{q,k,v,o}`, `self_attn.norm_{q,k}`, `cross_attn.{q,k,v,o}`, `cross_attn.norm_{q,k}`, `ffn.{0,2}`, `norm3`, `modulation`; top level `patch_embedding`, `text_embedding.{0,2}`, `time_embedding.{0,2}`, `time_projection.1`, plus `head`.

## R1. Wan is its own generator, sharing the worker

- **Decision:** `WanVideoGenerator` with its own builder and model directory, implementing `VideoGenerator`. The worker in `local/worker.rs` (one job at a time, `GpuLock`, cancel, release, out-of-memory recovery) becomes generic over a crate-private `Pipeline` trait, implemented by LTX's pipeline and Wan's.
- **Rationale:** LTX's tiers map draft/preview/final onto its own models; adding Wan as a third LTX variant would make "final" ambiguous. Separate generators make the choice one line (SC-005) and keep each family's limits and description its own. The worker is the costly part to get right and is reused unchanged in behaviour.
- **Alternatives:** a `Variant::Wan` inside `LocalVideoGenerator` (muddles tiers); a separate crate (duplicates the worker and the settings).

## R2. Features

- **Decision:** a `wan` feature, `wan = ["local", …]`, gating `local/wan/`. It combines with `local-cuda` and `local-flash-attn` as LTX does; no `wan-cuda`.
- **Rationale:** FR-013: LTX-only builds compile none of Wan. Wan users build the shared `local` machinery, which includes the LTX code; that's acceptable because the shared worker lives there.

## R3. Reading `.pth` files

- **Decision:** read the umT5 and VAE `.pth` files with `candle_core::pickle` (`read_all_with_key`). It is a restricted reader of PyTorch's zip format that interprets a fixed subset of pickle opcodes and never runs code. Each file's SHA-256 is checked against the pinned value first (FR-004).
- **Rationale:** "official downloads only". The official repo ships these as `.pth`.
- **Fallback:** if the reader can't handle a file (checked first, T004), use the official `Wan-AI/Wan2.2-TI2V-5B-Diffusers` repo's safetensors, with a name map. Converting files ourselves is not allowed.

## R4. Precision and memory plan

- **Decision:**
  - DiT: read F32 tensor by tensor and keep it as bf16 on the card (about 10 GB). Its activations at 768 × 512 are small (31 latent frames × 16 × 24 patches = 11,904 tokens), so it and the VAE can stay resident together.
  - umT5: run on the card in bf16 when a prompt isn't cached, then release it before the DiT runs; embeddings for the prompt and the official negative prompt are cached (LRU, as LTX's encodings are). The encoder's weights stay in RAM (11.4 GB) between jobs, or are re-read from the page cache, whichever measures better (T030).
  - VAE: bf16, decoded in tiles with overlap and blending (R6).
- **Rationale:** The spike's 19.6–22.1 GB peak came from the official code's f32 paths and whole-clip decode. Our LTX port shows bf16 plus a tiled decode fits. Running umT5 on the card for about a second beats minutes on the CPU in bf16. Moving the DiT on and off the card per phase (FR-007's "may") is kept as a fallback setting, `offload`, used only if measurement needs it.
- **Alternatives:** umT5 quantised on the CPU, as LTX's T5 (no official GGUF exists, and quantising ourselves needs a parity check; kept as a later option); keeping everything in f32 (does not fit).

## R5. The DiT

- **Decision:** a port of the official `WanModel` forward: patchify with a 3D conv (1 × 2 × 2), sinusoidal time embedding through `time_embedding` and `time_projection` to six modulation vectors per block, 3D RoPE split across frame, height and width, self-attention with RMS-normalised q and k, cross-attention to the text tokens, a GELU-tanh FFN, and the final head with its own modulation. Classifier-free guidance runs the conditional and unconditional passes as a batch of two.
- **TI2V specifics:** for image-to-video, the still's latent replaces the first latent frame, and that frame's per-token timestep is 0 at every step (the official `ti2v` mask). Text-to-video uses the same model without the mask.
- **Attention:** flash attention when `local-flash-attn` is on, otherwise the same SDPA path as LTX.

## R6. The VAE

- **Decision:** a port of the Wan 2.2 VAE's encoder and decoder (causal 3D convs, per-chunk temporal caching as the official code does, 16 × 16 spatial and 4× temporal compression, 48 latent channels with the official per-channel mean and std). Decoding works in spatial tiles with overlap and linear blending, reusing the LTX port's tiling helpers, and in temporal chunks as the official cache already does.
- **Rationale:** FR-008; the native-size failure was the whole-clip decode.

## R7. The scheduler

- **Decision:** UniPC multistep for flow matching (`bh2`, order 2, with the corrector), shift 5.0, 50 steps, the official sigma schedule; guidance 5.0; the official negative prompt as a constant.
- **Validation:** the timesteps, sigmas and one full step's update are compared with values dumped from the official code (R9).

## R8. Frames and sizes

- **Decision:** settings become per family: Wan's frame step is 4 (`4k + 1`), LTX's stays 8. Sizes are multiples of 32 for Wan (VAE 16 × patch 2). Wan's limits: 121 frames, 768 × 512 default; 1280 × 704 allowed (US4). The duration-to-frames rule from spec 024 uses the family's step.
- **Fps:** 24, as both families default to.

## R9. Matching the official code

- **Decision:** as with the LTX port (spec 023): reference tensors are dumped from the official code in the spike's venv into a directory outside the repo, and ignored tests compare against them: umT5 output on a fixed prompt; one DiT forward on fixed latents, timestep and embeddings; the UniPC timesteps and one step; the VAE encode and decode of a fixed 9-frame clip. Tolerances are stated per check (bf16 against f32: relative error under 1e-2 on the DiT, tighter on the scheduler).
- **No reference code or dumps** enter the repo; the dump script lives with the spike.

## R10. GPU sharing and RAM

- **Decision:** nothing new: Wan's jobs take the same `GpuLock` as LTX and the image model, and release on the same rules. RAM is measured on every run (SC-002 < 20 GB).
