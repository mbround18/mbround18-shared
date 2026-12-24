## Purpose
Music and speech generation ports. Both are object safe; hold `Arc<dyn MusicGenerator>` and `Arc<dyn SpeechGenerator>`.

- `MusicGenerator`: `label()`, `health()`, `compose(MusicRequest, CancellationToken) -> Audio`. `MusicRequest::new(prompt, seconds).with_seed(u64)`: instrumental only, 10–600 seconds.
- `SpeechGenerator`: `label()`, `health()`, `voices() -> Vec<String>` (default `Unsupported`), `speak(SpeechRequest, CancellationToken) -> Audio`. `SpeechRequest::new(text).with_voice(name)`: preset voices only; a name is 1–64 letters, digits, `_`, `-` or `.`.
- Prompts and lines are 1–2000 characters. `validate()` names the first bad field.
- `Audio { bytes, format: AudioFormat::{Wav, Mp3}, model, seed }`; `Audio::new` sniffs the format and refuses anything else. `AudioFormat::extension()`.
- `MusicHealth(arc)` and `SpeechHealth(arc)` are `mbr_health::HealthCheck`s named `music` and `speech`, `Down` with the error code.

`AudioError::code()` is one of `invalid_request`, `generator_unreachable`, `timeout`, `cancelled`, `bad_output` or `unsupported`. Errors never carry the prompt, the line or an address.

Spans: `audiogen.music` and `audiogen.speech` (`audiogen.adapter`, `audiogen.bytes`, `outcome`). Prompts and lines are never recorded. The crate initialises no subscriber.

## When not to use
- Do not use it to clone a voice; there is no such request, on purpose.
- Do not use it to mix sound or put it on a film; `mbr-ffmpeg`'s `plan::mix` does that.
- Do not use it to queue jobs; one call makes one sound and the consumer queues.

## Features
- `mem`: `MemMusic::new()` (an arpeggio of the length asked for) and `MemSpeech::new()` (a beep per word, a third of a second each; voices `low` and `high`), both WAV, both with `set_unreachable(bool)`.
- `testkit`: `run_music_suite(&dyn MusicGenerator)` and `run_speech_suite(&dyn SpeechGenerator)`.
- `ace-step`: `AceStep::builder("http://localhost:8080").timeout(..).poll(..).finish()` speaks to `ace-server` from `acestep.cpp`. A piece is two queued jobs, `lm` then `synth`; a cancel, timeout or error cancels the job on the server. MP3 at 256 kbit/s. Default timeout 20 minutes. The planning job can't be seeded, so a seed gives a similar piece, not the same one.
- `speech-api`: `SpeechApi::builder("http://localhost:8880/v1", "kokoro", "bm_george").api_key(SecretString).timeout(..).finish()` speaks the OpenAI speech API (`POST audio/speech`, WAV). `health()` reads `models`; `voices()` reads `audio/voices`, which Kokoro-FastAPI has and the API proper doesn't.

Transport errors and 401/403/404/408/429/5xx are `generator_unreachable` (`timeout` on a timeout); other statuses and answers that aren't audio are `bad_output`.

## Environment
None. The consumer gives the server addresses.

## Wiring example
```rust,no_run
use std::sync::Arc;
use mbr_audiogen::{AceStep, AudioError, CancellationToken, MusicGenerator, MusicRequest, SpeechApi, SpeechGenerator, SpeechRequest};

async fn demo() -> Result<(), AudioError> {
    let music: Arc<dyn MusicGenerator> = Arc::new(AceStep::builder("http://localhost:8085").finish()?);
    let voice: Arc<dyn SpeechGenerator> =
        Arc::new(SpeechApi::builder("http://localhost:8880/v1", "kokoro", "bm_george").finish()?);
    let tune = music.compose(MusicRequest::new("slow, warm lute and strings", 30), CancellationToken::new()).await?;
    let line = voice.speak(SpeechRequest::new("Long ago, a kobold found an egg."), CancellationToken::new()).await?;
    println!("{} and {}", tune.format.extension(), line.format.extension());
    Ok(())
}
```

## Test adapter
`MemMusic` and `MemSpeech` (feature `mem`) need no model, GPU or network. For your own adapter, run the `testkit` suites.
