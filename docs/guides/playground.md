# Playing with the generators

The playground is a web page for trying the generation crates: words, pictures, stickers (SVG), clips, music, narration and printable cards. Steps run in order, and a later step can use an earlier one's result, so one run can name a monster, paint it, animate it and print its card. It runs on your own machine and only listens there.

## Start it

You need an NVIDIA GPU with 24 GB, the CUDA toolkit, Docker with GPU support, and the picture and clip models (see [pictures](imagegen-local.md) and [clips](videogen-local.md)). Missing models are downloaded on first use.

```bash
make playground-text   # the language model, in Docker; downloads about 8 GB the first time
make playground-voice  # optional: the narrator, in Docker on the CPU; a 5 GB image the first time
make playground-music  # optional: the composer, in Docker; 8 GB of models and a long build the first time
make playground        # builds and serves http://127.0.0.1:8090
make playground-stop   # when you're done; the downloads are kept
```

No GPU? `make playground PLAYGROUND_FEATURES= PLAYGROUND_ARGS=--sample` runs every step with instant sample results, which is enough to try the page.

## Make a film from an idea

1. On **Storyboard**, type an idea, choose how many shots, and select **Plan the shots**.
2. Read the shots and change anything. The look at the top is added to every picture, so keep it to the art style. Describe a character in full in every shot they appear in, with the same words: the picture model sees one shot at a time.
3. Select **Paint the pictures**. Use **Another picture** on any you don't like.
4. Select **Make the film**. Clips are made one by one and joined.

Change a shot and make the film again: only that shot, and any that go on from it, is redone. **Starts from** lets a shot go on from the last frame of the one before, for a moment longer than one clip. A long chain drifts away from the first picture, so start from a new picture every few shots.

### Give it sound

Everything here is optional, and none of it repaints a picture or remakes a clip.

- **Music.** Under **Sound**, choose **Compose some** and name instruments, a tempo and a mood ("slow, warm lute and wooden flute"), or choose **My own file** for a recording of yours (MP3, WAV, FLAC, OGG, M4A, AAC or AIFF, up to 100 MB). It is repeated or cut to the film's length and faded at both ends. **Plan the shots** suggests a mood for you.
- **Narrator.** Pick a voice, then write a line under **Narrator says** on any shot. **Hear the line** plays it before you make the film. The music drops while the narrator speaks, and a shot holds its last frame if the line is longer than the clip.

Voices are presets; there is no voice cloning. Clips have no sound effects of their own. If you share a film, use music you have the right to use.

Clips use the larger model by default, about 75 seconds each on a 24 GB card (a 15 GB download the first time). **Draft** takes about 40 seconds, but it often turns creatures into people; use it only to check timing.

If something odd appears in a clip, it is usually because the movement was too big. The animator invents whatever it can't see, so keep the characters in view, ask for one small movement, and name them by their looks ("the orange kobold"), not "he". **Another take** tries again.

The same box also makes a single picture, clip, sticker, card or piece of writing.

## Build a pipeline yourself

1. On **Steps**, pick a starter, or add steps yourself.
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
| Music | `mbr-audiogen` | instrumental only; 10 seconds to 10 minutes |
| Narrator | `mbr-audiogen` | one line, in a preset voice |
| Your sound | nothing: it's your file | kept in `playground-runs/uploads` |
| Film | `mbr-ffmpeg` | joins clips in order, with music and a line over each clip if you choose them |

Trace for anything you want to keep: drawings by a small language model like the default are rough shapes, and a stronger vision model (`PLAYGROUND_TEXT_MODEL`) is worth trying if you want to use that route. Flat, simple pictures trace best. A painterly one is shrunk before tracing, which loses fine detail.

A picture takes about 40 to 75 seconds on a 24 GB card that also drives a desktop, mostly loading models: only one fits at a time.

## Results and settings

Each run is a folder in `playground-runs/`, which git ignores. Delete a folder to delete the run (restart the playground to clear it from the page). Sound files you add are kept in `playground-runs/uploads`, because several runs can share one.

| Flag | Variable | Default |
|---|---|---|
| `--port` | `PORT` | `8090` |
| `--runs-dir` | `PLAYGROUND_DIR` | `playground-runs` |
| `--text-url` | `PLAYGROUND_TEXT_URL` | `http://127.0.0.1:11435/v1` |
| `--text-model` | `PLAYGROUND_TEXT_MODEL` | `gemma3:12b` |
| `--music-url` | `PLAYGROUND_MUSIC_URL` | `http://127.0.0.1:8085` |
| `--voice-url` | `PLAYGROUND_VOICE_URL` | `http://127.0.0.1:8880/v1` |
| `--voice-model` | `PLAYGROUND_VOICE_MODEL` | `kokoro` |
| `--voice` | `PLAYGROUND_VOICE` | `bm_george` |
| `--sample` | `PLAYGROUND_SAMPLE` | off |

Pass flags through make with `PLAYGROUND_ARGS="--port 9000"`. There is no sign-in, so keep it on `127.0.0.1`.
