# Quickstart: validating the Wan adapter

All GPU steps run in a window agreed with ThunderForge, with the CUDA build environment from CONTRIBUTING.

## 1. CPU tests (CI)

```bash
cargo nextest run -p mbr-videogen --features wan,mem,testkit
```

Expected: file discovery and verification errors name the file; `4k + 1` frame rules and the duration mapping; limits; the testkit suite over a Wan-configured `MemVideoGenerator`; the generic worker's existing LTX tests unchanged; a build without `wan` compiles no Wan code (`cargo check -p mbr-videogen --features local`).

## 2. Parity (GPU, ignored tests)

Dump reference tensors with the spike's official code (script beside the spike, not in the repo), then run the ignored parity tests: umT5, one DiT forward, UniPC, VAE encode and decode. Each stays within its stated tolerance (research R9).

## 3. Clips (GPU)

The spike's five shots from a description and from a still at 768 × 512, 121 frames. Expected: each under 6 minutes (SC-001), peak RAM under 20 GB (SC-002), no out-of-memory with the desktop running.

## 4. Shared card

LTX draft → Z-Image still → Wan clip → LTX final on one `GpuLock`: all four succeed (SC-003).

## 5. Native size

One 1280 × 704, 121-frame clip finishes (SC-007).

## 6. Owner rating

The five description-only clips in the gallery next to the spike's official Wan clips; average at least 4.0 overall (SC-004).
