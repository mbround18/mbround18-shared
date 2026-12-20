# Spike 025 recommendation

**Outcome: adopt the LTX-Video 0.9.8 13B alongside the 2B as quality tiers (done in spec 026). Keep Wan 2.2 TI2V-5B as a candidate second adapter, specced on its own when there's a need for its look at five times the render time.**

Every number below is in [ledger.md](ledger.md). The owner rated all 60 clips (ledger, "Owner ratings"); most ratings were labelled, after a labelled first look, so they are an informed owner's judgement rather than a blind test.

## Why the 13B

- **Quality.** The owner judged the 13B's hands "leagues better" than the 2B's, and kept both models: the 2B for fast drafts, the 13B for finals.
- **Ratings.** The 13B averages 4.2 overall against the 2B's 3.4, and 5.0 against 3.3 on the hands, eyes and object-permanence tests (SC-004 asks for at least 1 point). From a still it scored 5 on every shot.
- **Cost.** At 768 × 512 and 121 frames, a 13B clip takes 61–63 s against the 2B's 27–29 s, with a peak of 21.3–21.5 GB against 16.4 GB (both with about 1.7 GB of desktop). RAM stays at 7.2 GB, the same as the 2B.
- **Fit.** It loads from Lightricks' official fp8 file through the same port as the 2B: same layout, same VAE, T5 and sigmas. Its decode needs smaller tiles, or it runs out of memory.
- **Sharing the card.** A Z-Image still, then 13B clips, under one exclusive `GpuLock` works (chunk 4: peak 21.8 GB).
- **Previews.** With the same seed, the 2B and the 13B frame a text-only shot differently, so the preview tier runs the 13B at 4 steps (about 40 s) and keeps the final's shot (SSIM 0.79–0.88 from a still). Fewer steps save little more, because the 13B's decode costs about 23 s at any step count.
- **Licence.** The same LTXV Open Weights License 0.X as the 2B: the $10M revenue threshold and the use restrictions are passed on to users, as they already are.

## Why not Wan 2.2 yet

- **Quality.** The owner found it "not bad at all", and wants to be able to pick between models. Rated 3.6 overall, and the best model from a description alone (4.0, against the 13B's 3.4); from a still it rates 3.2. On the hands, eyes and permanence tests it averages 3.7, short of SC-004's one point over the 2B. So a Wan adapter earns its cost for description-only clips, not for picture-first scenes, where the 13B leads.
- **Cost.** About 304–318 s per clip at 768 × 512, from a description or a still: five times the 13B final. Peak 19.6–22.1 GB of GPU memory, and 12.8–14.8 GB of RAM even with the text embeddings precomputed and the model offloaded to the CPU.
- **Size.** Its native 1280 × 704 did not finish on this card: 50 steps took about 14 minutes, then the official code's whole-clip VAE decode ran out of memory beside the desktop (ledger, Wan chunk 3). A port would need a tiled decode, as the LTX one has, and even then a native-size clip takes about 13× the LTX 13B final.
- **Licence.** Apache-2.0, with no revenue threshold: its main advantage.

## The cost of a Wan adapter in `mbr-videogen`

The LTX adapter is about 5,100 lines (`src/local/`), of which the model-specific part (`ltx/`) is about 2,800.

**Reused as is:**
- the `VideoGenerator` port, `testkit`, `MemVideoGenerator`, tiers and provenance;
- `GpuLock` sharing, the worker (one job at a time, cancel, out-of-memory recovery), the settings and limits;
- `encode_mp4`, `ClipPlan`, looping and `Scene`;
- the safe weights loader, seeded noise, the tiling helpers.

**New, and about as large as `ltx/` or larger (an estimate of 3,000–4,000 lines):**
- **umT5-XXL encoder.** The crate's T5 is the plain T5 v1.1; umT5 has a relative position bias in every layer and its own tokenizer. It is 11 GB in bf16, so it either runs quantised on the CPU, like LTX's T5, or needs a GGUF of it.
- **The Wan 2.2 DiT** (5B): 3D RoPE and its own block layout. Its forward is simpler than LTX's, but it runs twice per step (classifier-free guidance), for 50 steps.
- **The Wan 2.2 VAE** (16 × 16 spatial and 4× temporal compression): new encoder and decoder, with tiled decoding.
- **The UniPC scheduler** with shift 5.0.
- **Memory.** It fits only with CPU offload of the model between phases; that needs the worker to move parts of the model on and off the GPU, which nothing in the crate does yet.

The time to port is dominated by matching the reference numerically, as the LTX port was, plus the offload. That would be a spec of its own, of about spec 023's size.

## What to do next

1. Ship spec 026 (tiers: draft 2B, preview and final 13B).
2. Spec a Wan adapter only when a project needs its look, its licence, or its native size; start that spec from this estimate.
