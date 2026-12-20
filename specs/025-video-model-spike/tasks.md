# Tasks: Spike 025, the next local video model

**Input**: `specs/025-video-model-spike/` (spec, plan, research, data-model, contracts/ledger.md, quickstart)

**Tests**: none. Nothing ships (plan, Constitution IV). Each step is checked by its output instead.

`S` = `~/development/spikes/025`, outside the repository. `W` = the worktree `../mbround18-crates-025-spike` on branch `025-spike-code`, which is never merged.

## Phase 1: Setup (no GPU)

- [x] T001 Create the worktree `W` on the new branch `025-spike-code` from `025-video-model-spike`, and the directories `S/{stills,runs,compare}`.
- [x] T002 [P] Download the official 13B file `Lightricks/LTX-Video` `ltxv-13b-0.9.8-distilled-fp8.safetensors` (15.69 GB) into `S/models/`. Check its SHA-256 against the LFS id `111a3d07baa1…`.
- [x] T003 [P] Download `Wan-AI/Wan2.2-TI2V-5B` (all files, about 34 GB) into `S/models/wan22-ti2v-5b/`. Check the SHA-256 of each large file against its LFS id.
- [x] T004 [P] Set up `S/wan22/`:
  - clone `Wan-Video/Wan2.2` and pin its commit;
  - `uv venv -p 3.12`;
  - install its requirements (flash-attn optional);
  - check that `python generate.py --help` lists `ti2v-5B`.
- [x] T005 [P] Write `S/shots.toml` with the five shots in data-model.md: their stills, motions and seeds.

## Phase 2: Foundational (the harness; blocks the LTX runs)

- [x] T006 In `W`:
  - add `ltxv_098_13b_distilled()` to `crates/mbr-videogen/src/local/ltx/config.rs`, with the values from research R1;
  - make the pipeline's preset selectable;
  - add the 13B's per-block skip (`skip_block_list [42]`) only if the transformer uses it at guidance 1.0. It does not at cfg 1, so record that and leave it out.
- [x] T007 In `W`, add `examples/spike025.rs probe-13b <file>`: list the file's tensor names, shapes and dtypes, and compare them with what the 13B preset loads. **Done when** nothing is missing and no shape is wrong. Record the dtypes, which say whether scales are stored for the fp8 weights.
- [x] T008 In `W`, run the 13B from the official fp8 file (route 1 in R2):
  - keep its linear weights as fp8 on the GPU, and convert each one to bf16 just before its matmul (using any scales the file stores);
  - drop the transformer before the VAE decode.

  If candle cannot hold fp8 on CUDA, fall back to route 2 (a local Q8_0 quantisation) and record why.
  - *Done as:* candle 0.11.1 holds F8E4M3, but cannot cast it on CUDA. `to_dtype` looks up the kernel `cast_f8e4m3_bf16`, while the PTX defines `cast_f8_e4m3_bf16`, so CUDA reports "named symbol not found".
  - So the fp8 bytes are held as `u8` and converted with a 256-entry bf16 lookup table (`index_select`). That is exact, and still route 1: official bytes, converted per layer.
  - The default decode ran out of memory, so the 13B uses decode tiles of 12 latent pixels (overlap 2) and chunks of 4+1 latent frames, every 3.
- [x] T009 In `W`, finish `examples/spike025.rs`:
  - `stills`: Z-Image, one PNG per shot at 1152 × 768 and 1280 × 704;
  - `ltx <2b|13b> <mode> <WxH>`: 121 frames, writing the MP4 and the Run JSON with `nvidia-smi` and `VmHWM` sampling;
  - `share <2b|13b>`: a Z-Image still, then a clip under one Exclusive `GpuLock`, recording the switch time.

## Phase 3: US2, measure each model (P1)

Every window below is cleared with ThunderForge first, which is then told "done".

- [x] T010 [US2] Window 1:
  - `stills`;
  - `ltx 2b` for t2v and i2v at 768 × 512;
  - `ltx 13b` for t2v and i2v at 768 × 512;
  - `share 13b`.

  Check that every MP4 has 121 frames at 24 fps (ffprobe).
- [ ] T011 [US2] Window 2: Wan TI2V-5B at 768 × 512, t2v and i2v, through `S/wan22/run.sh`, with the same Run JSON fields (peak VRAM by sampler, RSS of the Python process). If 768 × 512 errors, record `not run` and its reason.
- [ ] T012 [US2] Window 3: Wan at 1280 × 704, t2v and i2v. Also LTX 2B and 13B at 1216 × 704 (their nearest native size) where memory allows; otherwise record `oom`.

## Phase 4: US1, rate blind (P1)

- [ ] T013 [US1] Write `S/compare.sh`:
  - tile each shot × mode × size as A|B|C with ffmpeg (`hstack` plus labels), in a seeded order, using a grey "not rendered" tile for missing clips;
  - write the sealed `S/key.json`.
- [ ] T014 [US1] Send the comparisons to the owner and collect their ratings (contracts/ledger.md). Do not open `key.json` until every sheet is complete.

## Phase 5: US3, decide (P2)

- [ ] T015 [US3] Reveal the key, and fill `specs/025-video-model-spike/ledger.md` (setup, runs, sharing, ratings, findings).
- [ ] T016 [US3] Write `specs/025-video-model-spike/recommendation.md`: the choice, the evidence, the licence terms, and the port estimate (reused and new parts, sized).

## Phase 6: Polish

- [ ] T017 Save the `W` diff as `S/025-spike-code.patch`, then remove the worktree and delete the branch. List what is left under `S` in the ledger (SC-005). Add an "as built" note to `plan.md`.

## Dependencies

- T001 → T006–T009 → T010.
- T002 → T007 and T008.
- T003 and T004 → T011.
- T010–T012 → T013 → T014 → T015 → T016 → T017.
- T002–T005 run in parallel; they are downloads and setup, with no GPU.

## Strategy

- **The first useful result is T010:** the 2B against the 13B, on our own port, in one short window.
- Wan follows in longer windows.
- Results can go to the owner after T010, as an early look before the blind rating, only if they ask. The rating itself waits for all three models.
