# Quickstart: checking spec 024

## On the CPU, as CI does

```sh
cargo test -p mbr-videogen --locked --features mem,testkit,local,compose
cargo clippy -p mbr-videogen --locked --features mem,testkit,local,compose --all-targets -- -D warnings
make check-features   # compose builds alone, without candle
```

Expect:
- `tests/looping.rs`: plan maths (10 s at 24 fps with a 1 s loop → keep 240, make ≥ 264); the blend weights and the seam; strict requests unchanged.
- `tests/scene.rs`, with fakes:
  - picture size 1152 × 768 for a 768 × 512 clip;
  - three candidates with seeds S, S+1, S+2, and the chosen one animated;
  - progress in order;
  - cancel in each phase;
  - an image `OutOfMemory` keeps its code.
- The conformance suite includes `loops_to_length` for `MemVideoGenerator`.

## On the GPU (by hand)

Message the ThunderForge session first. Then:

```sh
MBR_IMAGEGEN_MODEL_DIR=… MBR_VIDEOGEN_MODEL_DIR=… CANDLE_FLASH_ATTN_BUILD_DIR=… make test-gpu
```

`tavern_scene_loops_for_ten_seconds` renders the tavern scene: 3 candidates, 10 s, looping. Expect:
- at least 240 frames;
- under 2 min (SC-002);
- seam difference ≤ the clip's median neighbouring-frame difference (SC-003);
- `target/videogen-gpu/scene-tavern.mp4` written.
