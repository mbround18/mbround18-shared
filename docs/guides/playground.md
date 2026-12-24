# Playing with the generators

The playground is a web page for trying the generation crates: words, pictures, stickers (SVG), clips and printable cards. Steps run in order, and a later step can use an earlier one's result, so one run can name a monster, paint it, animate it and print its card. It runs on your own machine and only listens there.

## Start it

You need an NVIDIA GPU with 24 GB, the CUDA toolkit, Docker with GPU support, and the picture and clip models (see [pictures](imagegen-local.md) and [clips](videogen-local.md)). Missing models are downloaded on first use.

```bash
make playground-text   # the language model, in Docker; downloads about 8 GB the first time
make playground        # builds and serves http://127.0.0.1:8090
make playground-text-stop   # when you're done; the download is kept
```

No GPU? `make playground PLAYGROUND_FEATURES= PLAYGROUND_ARGS=--sample` runs every step with instant sample results, which is enough to try the page.

## Make something

1. Pick a starter, or add steps yourself.
2. Change the descriptions. To use the words from an earlier step, select its name under the box; it goes in as `{{name}}`.
3. Select **Run everything**. Results appear beside each step.
4. To redo part of it, run from that step: everything before it is kept.

| Step | Made by | Good to know |
|---|---|---|
| Words | a local language model | none of our crates write text; `mbr-svggen`'s chat client talks to Ollama |
| Picture | `mbr-imagegen` | the same seed and description give the same picture |
| Sticker | `mbr-svggen` | trace a picture into flat shapes, or have the language model draw one |
| Clip | `mbr-videogen` | starts from a picture or a description |
| Card | `mbr-typst` | a one-page PDF |

Trace for anything you want to keep: drawings by a small language model like the default are rough shapes, and a stronger vision model (`PLAYGROUND_TEXT_MODEL`) is worth trying if you want to use that route. Flat, simple pictures trace best. A painterly one is shrunk before tracing, which loses fine detail.

A picture takes about 40 to 75 seconds on a 24 GB card that also drives a desktop, mostly loading models: only one fits at a time.

## Results and settings

Each run is a folder in `playground-runs/`, which git ignores. Delete a folder to delete the run (restart the playground to clear it from the page).

| Flag | Variable | Default |
|---|---|---|
| `--port` | `PORT` | `8090` |
| `--runs-dir` | `PLAYGROUND_DIR` | `playground-runs` |
| `--text-url` | `PLAYGROUND_TEXT_URL` | `http://127.0.0.1:11435/v1` |
| `--text-model` | `PLAYGROUND_TEXT_MODEL` | `gemma3:12b` |
| `--sample` | `PLAYGROUND_SAMPLE` | off |

Pass flags through make with `PLAYGROUND_ARGS="--port 9000"`. There is no sign-in, so keep it on `127.0.0.1`.
