# Quickstart: validating mbr-models

## 1. Offline suite (CI)

```bash
cargo test -p mbr-models --all-features
cargo test -p mbr-imagegen -p mbr-videogen --features models,mem
```

Expected: everything passes with no internet. The fake Hub covers:
- redirects to a second host, with the token dropped there;
- resume with `206`, and a server that ignores `Range`;
- checksum and size mismatches;
- cancel; offline mode; too little space;
- two processes downloading the same entry.

## 2. Adopt the owner's existing cache (no network)

With the shipped manifests, on the GPU box:

```bash
HF_HUB_OFFLINE=1 cargo run -p mbr-models --example adopt --features download
```

Expected:
- Z-Image-Turbo and the LTX 2B report `ok` after one full hash (minutes; the 13B is not yet in the hub).
- A second run answers in well under a second (stamps).

Then import the two loose copies:
- the 13B fp8 file from `~/development/spikes/025/models/` as `ltx-video-13b`;
- `~/development/spikes/zimage-bf16` as the derived entry `z-image-turbo-bf16`.

`df` should show no growth, because the files are hard-linked. After that, the spike copies can be deleted.

## 3. Live download (ignored test)

```bash
MODELS_LIVE=1 cargo test -p mbr-models --features download --test live -- --ignored
```

Expected:
- it pins a small public repository and downloads it into a temporary hub;
- it checks the layout against what `huggingface_hub` would write;
- if `python3 -c "import huggingface_hub"` works, Python loads the snapshot with `HF_HUB_OFFLINE=1`.

## 4. Generators from the store (GPU, with ThunderForge's OK)

```bash
make test-gpu   # with MBR_IMAGEGEN_MODEL_DIR / MBR_VIDEOGEN_MODEL_DIR unset, they use from_store
```

Expected: the existing GPU smoke tests pass unchanged (SC-006).
