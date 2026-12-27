# mbr-audiogen

Music from a description and lines read aloud, from models on your own machine. Voices can be presets or made up from a description. Three ports, three adapters and in-memory generators for tests.

```toml
[dependencies]
mbr-audiogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3", features = ["ace-step", "speech-api", "qwen-tts"] }

[dev-dependencies]
mbr-audiogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.3", features = ["mem", "testkit"] }
```

Guide: [`docs/guides/audiogen.md`](../../docs/guides/audiogen.md).

## Purpose

- `MusicGenerator` makes instrumental music, 10 seconds to 10 minutes long.
- `SpeechGenerator` reads a line, in a preset voice or a made one.
- `VoiceDesigner` makes up a voice from words ("an old, gravelly mercenary"). The `VoiceProfile` can be saved and reads any line after that in the same voice.

Voices are presets or made from words, never from a recording of a person. There is no voice cloning, on purpose.

Errors have the same codes as `mbr-imagegen` and `mbr-videogen`, and prompts, lines and descriptions are never logged.

## When not to use

- Mixing, ducking, or putting sound on a film: that is `mbr-ffmpeg`'s `plan::mix`.
- Sound effects: the open models that make good ones don't allow commercial use.

## Features

| Feature | Adds |
|---|---|
| `mem` | `MemMusic` and `MemSpeech`: tones and made-up voices, for tests |
| `testkit` | the conformance suites |
| `ace-step` | `AceStep`: music from an ACE-Step 1.5 server |
| `speech-api` | `SpeechApi`: any server with the OpenAI speech API, such as Kokoro-FastAPI; presets only |
| `qwen-tts` | `QwenTts`: makes voices and reads in them, with two `qwentts.cpp` servers |

None is on by default.

## Wiring example

```rust
use mbr_audiogen::{CancellationToken, MemMusic, MusicGenerator, MusicRequest};

async fn tune(music: &dyn MusicGenerator) -> Result<usize, mbr_audiogen::AudioError> {
    let request = MusicRequest::new("a quiet tavern, lute and fiddle", 30);
    let tune = music.compose(request, CancellationToken::new()).await?; // Err(e) => e.code()
    Ok(tune.bytes.len())
}
let _ = tune(&MemMusic::new());
```
