# Playing with the generators

The playground is a web page for trying the generation crates: words, pictures, stickers (SVG), clips, music, narration and printable cards. Steps run in order, and a later step can use an earlier one's result, so one run can name a monster, paint it, animate it and print its card. It runs on your own machine and only listens there.

## Start it

You need an NVIDIA GPU with 24 GB, the CUDA toolkit, Docker with GPU support, and the clip model (see [clips](videogen-local.md)). Missing models are downloaded on first use.

```bash
make playground-text   # the language model, in Docker; downloads about 8 GB the first time
make playground-image  # the painter, in Docker; downloads about 9 GB the first time
make playground-voice  # optional: the narrator, in Docker on the CPU; a 5 GB image the first time
make playground-voices # optional: voices made from words, in Docker on the CPU; 4.5 GB of models the first time
make playground-music  # optional: the composer, in Docker; 8 GB of models and a long build the first time
make playground        # builds and serves http://127.0.0.1:8090
make playground-stop   # when you're done; the downloads are kept
```

No GPU? `make playground PLAYGROUND_FEATURES= PLAYGROUND_ARGS=--sample` runs every step with instant sample results, which is enough to try the page.

## Make a film from an idea

1. On **Storyboard**, type an idea, choose how many shots, and select **Plan the shots**.
2. Read the shots and change anything. The look at the top is added to every picture, so keep it to the art style. The painter sees one shot at a time, so for anyone who appears more than once, [keep them as a character](#keep-the-same-characters-and-places) instead of describing them again.
3. Select **Paint the pictures**. Use **Another picture** on any you don't like.
4. Select **Make the film**. Clips are made one by one and joined.

Change a shot and make the film again: only that shot, and any that go on from it, is redone. **Starts from** lets a shot go on from the last frame of the one before, for a moment longer than one clip. A long chain drifts away from the first picture, so start from a new picture every few shots.

### Keep the same characters and places

**Cast and places** holds what should stay the same from shot to shot and from film to film.

1. Set the **Look** at the top. Name a kind of film ("anime film still, soft warm colours"). Naming paint or paper, such as watercolour, leaves ragged white edges.
2. Select **Add a character**. Say what they are in a few words ("small orange kobold") and what they look like. How they move, what they are like and [how they sound](#give-a-character-a-voice-of-their-own) are optional, and go into every shot they are in.
3. Select **Draw it**, or start from a picture of your own. You get them from the front, side and back. **Keep this one** makes it the picture every shot is painted from.
4. **Draw it** again under the first picture for their face up close. Close-ups are painted from it, and other shots from both pictures while there is room (four pictures at most, with the place). That keeps small details, such as a scar or a glowing eye, where they belong.
5. For a van, a sword or anything else that comes back, tick **A thing, like a van or a sword**, and choose it in shots like a character.
6. **Add a place** works the same way, with one picture for each **view**: the hearth, the front door. The painter can't walk around a room, so add a view for every direction you want to film from, and say what is where in each.

On **Storyboard**, a film is a list of scenes. A scene has one place and one light. Leave the house, fight in the forest and come home: that is three scenes, and the first and last use the same place with a different light. In each shot, choose who is in it and which view it is seen from, and call them by name. **Close-up** blurs the place behind them.

If you change a character or a place, only the shots that use it are made again. If someone appears twice in a picture, use **Another picture**; it happens most in rooms with several empty chairs. Three characters is the most one shot can hold.

### Give a character a voice of their own

A character speaks with a preset, or with a voice made for them. Start the voice maker with `make playground-voices`; it uses the CPU, about 8 GB of memory, and none of the graphics card. Then, on a saved character in **Cast and places**:

1. Under **How they sound**, say it in words: age, pitch, texture, pace and mood ("a man in his fifties, very deep and gravelly, slow and dry"). Leave it empty to have it made from how they look and act. Save.
2. Select **Make a voice for them**. You get three to listen to, in under a minute on a fast CPU.
3. **Keep** the one that fits, or **Make three more**.
4. **Try a line** says anything you type the way they sound now.

Only their spoken lines and the film are made again; pictures and clips stay. Films made before keep the voice they had. **Use a preset instead** goes back.

Voices come from words only. There is nowhere to add a recording of a person, so don't describe a real one either.

### Camera moves, impacts, titles and cuts

Open **Effects** on a shot:

- **Camera** pushes in, pulls out, pans or tilts through the shot. The animator mostly ignores camera directions, so choose them here.
- **Sound as it starts** adds a click, a whoosh, an engine, beeps or thunder.
- **Moment** makes a shot a hit (a flash, a shake and a boom) or slow motion.
- **Comes in with** starts a shot with a plain cut, a dissolve from the last one, a fade from black, or a whip-pan.
- **Title over it** puts words on the shot.

**Background sound** on a scene is heard all through it: rain, wind, a fire, an engine or a hum. Changing any of these only cuts the film again.

**Make an intro** on a character fills a four-shot storyboard, about 16 seconds: where they are, what they do, a hit with their name, and a close-up. Change it like any other.

### Make it longer

A film can have 160 shots, about ten minutes. Plan it a part at a time, up to 24 shots each: type what happens next and select **Add to the end of my storyboard**. Your cast and places are shared by all of it. Allow about 75 seconds of work for each shot.

### Give it sound

Everything here is optional, and none of it repaints a picture or remakes a clip.

- **Music.** Under **Sound**, choose **Compose some** and name instruments, a tempo and a mood ("slow, warm lute and wooden flute"), or choose **My own file** for a recording of yours (MP3, WAV, FLAC, OGG, M4A, AAC or AIFF, up to 100 MB). It is repeated or cut to the film's length and faded at both ends. **Plan the shots** suggests a mood for you.
- **Narrator.** Pick a voice, then write a line under **Narrator says** on any shot. **Hear the line** plays it before you make the film. The music drops while the narrator speaks, and a shot holds its last frame if the line is longer than the clip.

Voices are presets or made from words, never from a recording of a person. Clips have no sound effects of their own. If you share a film, use music you have the right to use.

Clips use the larger model by default, about 75 seconds each on a 24 GB card (a 15 GB download the first time). **Draft** takes about 40 seconds, but it often turns creatures into people; use it only to check timing.

A clip needs about 19 GB of free graphics memory. If the card runs out, close other apps that use it, or stop the painter and composer once the pictures and music are made (`make playground-stop`). Then make the film again: what is finished is kept.

If something odd appears in a clip, it is usually because the movement was too big. Or the words don't match the picture: if you wrote "green armchair" and the painter used the beige one, change the words. The animator invents whatever it can't see, so keep the characters in view, ask for one small movement, and name them by their looks ("the orange kobold"), not "he". **Another take** tries again.

The same box also makes a single picture, clip, sticker, card or piece of writing.

## Build a pipeline yourself

1. On **Steps**, pick a starter, or add steps yourself.
2. Change the descriptions. To use the words from an earlier step, select its name under the box; it goes in as `{{name}}`.
3. Select **Run everything**. Results appear beside each step.
4. To redo part of it, run from that step: everything before it is kept.

| Step | Made by | Good to know |
|---|---|---|
| Words | a local language model | none of our crates write text; `mbr-svggen`'s chat client talks to Ollama |
| Picture | `mbr-imagegen` | the same seed and description give the same picture; can be painted from up to four others |
| Sticker | `mbr-svggen` | trace a picture into flat shapes, or have the language model draw one |
| Clip | `mbr-videogen` | starts from a picture or a description |
| Card | `mbr-typst` | a one-page PDF |
| Music | `mbr-audiogen` | instrumental only; 10 seconds to 10 minutes |
| Narrator | `mbr-audiogen` | one line, in a preset voice, or a character's own |
| Your sound | nothing: it's your file | kept in `playground-runs/uploads` |
| Film | `mbr-ffmpeg` | joins clips in order, with hits, titles, transitions, music and lines if you choose them |

Trace for anything you want to keep: drawings by a small language model like the default are rough shapes, and a stronger vision model (`PLAYGROUND_TEXT_MODEL`) is worth trying if you want to use that route. Flat, simple pictures trace best. A painterly one is shrunk before tracing, which loses fine detail.

A picture takes about 3 to 10 seconds on a 24 GB card, and the first one after a start about 30.

## Results and settings

Each run is a folder in `playground-runs/`, which git ignores. Delete a folder to delete the run (restart the playground to clear it from the page). Sound files you add are kept in `playground-runs/uploads`, because several runs can share one. Your characters, their voices and places are in `playground-runs/library`.

| Flag | Variable | Default |
|---|---|---|
| `--port` | `PORT` | `8090` |
| `--runs-dir` | `PLAYGROUND_DIR` | `playground-runs` |
| `--text-url` | `PLAYGROUND_TEXT_URL` | `http://127.0.0.1:11435/v1` |
| `--text-model` | `PLAYGROUND_TEXT_MODEL` | `gemma3:12b` |
| `--image-url` | `PLAYGROUND_IMAGE_URL` | `http://127.0.0.1:8086` |
| `--image-model` | `PLAYGROUND_IMAGE_MODEL` | `FLUX.2 klein 4B` |
| `--music-url` | `PLAYGROUND_MUSIC_URL` | `http://127.0.0.1:8085` |
| `--voice-url` | `PLAYGROUND_VOICE_URL` | `http://127.0.0.1:8880/v1` |
| `--voice-model` | `PLAYGROUND_VOICE_MODEL` | `kokoro` |
| `--voice` | `PLAYGROUND_VOICE` | `bm_george` |
| `--voice-design-url` | `PLAYGROUND_VOICE_DESIGN_URL` | `http://127.0.0.1:8087` |
| `--voice-read-url` | `PLAYGROUND_VOICE_READ_URL` | `http://127.0.0.1:8088` |
| `--sample` | `PLAYGROUND_SAMPLE` | off |

Pass flags through make with `PLAYGROUND_ARGS="--port 9000"`. There is no sign-in, so keep it on `127.0.0.1`.
