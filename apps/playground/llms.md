## Purpose
A local web app for trying the generation crates by hand. A run is an ordered list of steps (`text`, `note`, `board`, `image`, `svg`, `video`, `film`, `card`); a later step uses an earlier one's words (`{{id}}`) or picture. It wires `mbr-imagegen`, `mbr-svggen`, `mbr-videogen`, `mbr-ffmpeg` and `mbr-typst` together on one GPU. Guide: `docs/guides/playground.md`.

## When not to use
- Do not deploy it. It has no sign-in, runs one job at a time and listens on `127.0.0.1`.
- Do not depend on it. Use the crates.

## Features
- `gpu`: the real picture and clip models (CUDA). Without it, run with `--sample`.
- `gpu-flash`: `gpu` with flash attention (a build of about 45 minutes the first time).
- The picture and clip generators share a `GpuLock` and are released before the language model runs.
- `GET /api/status`, `GET|POST /api/runs`, `GET /api/runs/{id}`, `POST /api/runs/{id}/cancel`, `GET /api/runs/{id}/files/{name}`. `POST` takes `{ steps, reuse?: { run, step? }, only?: [id] }`; `reuse` keeps an earlier run's results before `step`, or every unchanged one without it; `only` runs those steps and what they need.
- `board` has the language model plan up to 24 shots from an idea; `film` joins clips. A `video` can start from an earlier clip's last frame.
- Each run is a folder with `run.json` and `<step id>.<extension>` files. Runs survive a restart.

## Environment
- `HOST`, `PORT` (8090), `STATIC_DIR`, `PLAYGROUND_DIR`, `PLAYGROUND_TEXT_URL`, `PLAYGROUND_TEXT_MODEL`, `PLAYGROUND_SAMPLE`.

## Wiring example
```rust
// make playground-text   # the language model, once
// make playground        # http://127.0.0.1:8090
// Without a GPU:
//   cargo run -p playground -- --sample --static-dir apps/playground-web/dist
fn main() {}
```

## Test adapter
`tests/api.rs` runs whole pipelines through the router with `Engines::sample` and a scripted language model: no GPU, no network.
