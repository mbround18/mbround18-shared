# mbr-audiogen

Music from a description and lines read aloud, from models on your own machine. Two ports, two adapters and in-memory generators for tests.

```toml
[dependencies]
mbr-audiogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["ace-step", "speech-api"] }

[dev-dependencies]
mbr-audiogen = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.2", features = ["mem", "testkit"] }
```

Guide: [`docs/guides/audiogen.md`](../../docs/guides/audiogen.md).

## Purpose

- `MusicGenerator` makes instrumental music, 10 seconds to 10 minutes long.
- `SpeechGenerator` reads a line in one of the server's preset voices. There is no voice cloning, on purpose.

Errors have the same codes as `mbr-imagegen` and `mbr-videogen`, and prompts are never logged.

## When not to use

- Mixing, ducking, or putting sound on a film: that is `mbr-ffmpeg`'s `plan::mix`.
- Sound effects: the open models that make good ones don't allow commercial use.

## Features

| Feature | Adds |
|---|---|
| `mem` | `MemMusic` and `MemSpeech`: tones, for tests |
| `testkit` | the conformance suites |
| `ace-step` | `AceStep`: music from an ACE-Step 1.5 server |
| `speech-api` | `SpeechApi`: any server with the OpenAI speech API, such as Kokoro-FastAPI |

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
