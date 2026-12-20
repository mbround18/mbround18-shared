# Quickstart: validating LTX quality tiers

## CPU (no GPU, runs in CI)

```bash
make test                                   # whole workspace
cargo nextest run -p mbr-videogen --features mem,testkit,compose --test tiers
cargo nextest run -p mbr-imagegen --features local --lib weights   # the fp8 decode table
```

What to expect:
- every F8E4M3FN byte decodes to the value the format defines (0x38 → 1.0, 0x7e → 448, 0x01 → 2⁻⁹, sign bit);
- tier resolution gives Draft → 2B, and Preview and Final → 13B;
- `mem` reports the tier and the model;
- the testkit passes for every default tier and every override;
- a missing 13B file refuses only 13B-tier requests.

## GPU (ignored tests; coordinate the window with ThunderForge first)

The model directory holds:
- `ltxv-2b-0.9.8-distilled.safetensors`
- `ltxv-13b-0.9.8-distilled-fp8.safetensors` (SHA-256 `111a3d07baa17f520e98b571e7916139ae0865c9a24b7534529d6b9e74264db3`, from `Lightricks/LTX-Video`)
- `text_encoder_gguf/`

```bash
MBR_VIDEOGEN_MODEL_DIR=... MBR_IMAGEGEN_MODEL_DIR=... make test-gpu
```

What to expect:
- `tiers_share_one_card` runs a sequence on a shared Exclusive lock: draft, a Z-Image still, preview, final, then a draft override on a final generator. All five succeed, each clip reports its tier and model, and no job runs out of memory.
- `final_tier_renders_in_time`: 121 frames at 768 × 512 in under 90 s. `draft` takes under 40 s, and `preview` at most half the final's time.

## By eye (owner)

Render one image-anchored shot as draft, preview and final with the same seed. Then check that the preview is a fair guide to the final (SC-006).
