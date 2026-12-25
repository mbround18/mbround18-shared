# Making music and speech with mbr-audiogen

`mbr-audiogen` makes sound with models on your own machine: instrumental music from a description, and lines read aloud in a preset voice or one made from words. Putting that sound on a film is `mbr-ffmpeg`'s job (step 4). Crate reference: [`crates/mbr-audiogen/llms.md`](../../crates/mbr-audiogen/llms.md).

## 1. Start the servers

Each generator talks to a small local server, so your program links no model code and either server can be swapped.

| | Music | Speech |
|---|---|---|
| Model | ACE-Step 1.5 | Kokoro |
| Server | `ace-server` from [acestep.cpp](https://github.com/ServeurpersoCom/acestep.cpp) | [Kokoro-FastAPI](https://github.com/remsky/Kokoro-FastAPI) |
| Runs on | NVIDIA card, or slowly on the CPU | CPU |
| Speed | Under a minute for a short piece on a recent card | A second or two a line |

This repository has both ready: `make playground-music` (downloads about 8 GB the first time) and `make playground-voice`. The compose services in `apps/playground/compose.yaml` are a starting point for your own project.

## 2. Ask for music

```rust,ignore
let music = AceStep::builder("http://127.0.0.1:8085").finish()?;
let request = MusicRequest::new("slow, warm lute and strings, a quiet tavern", 30);
let tune = music.compose(request, cancel).await?;
tokio::fs::write(format!("tune.{}", tune.format.extension()), &tune.bytes).await?;
```

- Pieces are 10 seconds to 10 minutes long and always instrumental.
- Name instruments, a tempo and a mood. Naming a band or a song doesn't help.
- The same seed gives a similar piece, not the same one: the model plans each piece first, and that part can't be seeded. Keep the files you like.
- Dropping or cancelling a call also stops it on the server.

## 3. Read a line

```rust,ignore
let voice = SpeechApi::builder("http://127.0.0.1:8880/v1", "kokoro", "bm_george").finish()?;
let line = voice.speak(SpeechRequest::new("Long ago, a kobold found an egg."), cancel).await?;
```

`voices()` lists the presets, where the server can. Any server with the OpenAI speech API works; one that wants a key gets `.api_key(SecretString)`. 
### Make a voice

`VoiceDesigner` makes up a voice from a description, and `QwenTts` (feature `qwen-tts`) is one that also reads in it:

```rust,ignore
let qwen = QwenTts::builder("http://127.0.0.1:8087", "http://127.0.0.1:8088").finish()?;
let request = VoiceRequest::new(
    "A man in his fifties. Very low, rough and gravelly. A tired, dry mercenary, slow and heavy.",
    "I've walked this road more times than I can count.",
    1,
);
let profile = VoiceProfile::design(&qwen, request, cancel.clone()).await?;
tokio::fs::write("redline.json", profile.to_json()).await?;

let line = SpeechRequest::new("Strap in.").with_profile(profile);
let audio = qwen.speak(line, cancel).await?;
```

- Describe age, pitch, texture, pace and attitude. Another seed gives another voice for the same words, so make a few and keep the best.
- Keep the profile, not the description: describing the voice again gives somebody else. `VoiceProfile::from_json` brings it back.
- It takes two servers from [qwentts.cpp](https://github.com/ServeurpersoCom/qwentts.cpp), as each holds one model: `VoiceDesign` makes samples and `Base` reads. Both run on a CPU. `make playground-voices` starts them.
- `SpeechApi` has presets only, so it answers `Unsupported` for a profile. Nothing falls back to another voice.

**Voices are presets or made from words, never from a recording of a person.** The model could copy a recording, so the crate has no request that takes one: a profile comes from a designer or from a file that a profile was saved to. Someone's voice is theirs, and a tool that copies it in one call will be used on people who never agreed.

## 4. Put it on a film

```rust,ignore
let ffmpeg = Ffmpeg::default();
let sound = Soundtrack {
    music: Some("tune.mp3".into()),
    lines: vec![Line { path: "line.wav".into(), at_ms: 300 }],
};
ffmpeg.mix(&plan::mix(film_length_ms), film, &sound, output).await?;
```

The music is repeated or cut to the film's length, faded at both ends and lowered while someone speaks. A line longer than its shot needs the shot held: measure it with `Ffmpeg::sound_length` and give `plan::join(..).holding(..)` the difference.

## 5. Test without a model

Turn on `mem` in your dev-dependencies. `MemMusic` plays an arpeggio of the length you ask for and `MemSpeech` beeps once per word, at its own pitch for each made voice, so tests can check lengths and timing with real WAV files. `set_unreachable(true)` tries the error path. An adapter of your own should pass `testkit::run_music_suite`, `testkit::run_speech_suite` or `testkit::run_voice_suite`.

## 6. Handle errors

`AudioError::code()` gives the same stable codes as `mbr-imagegen` and `mbr-videogen`. `generator_unreachable` nearly always means the server isn't running. `MusicHealth`, `SpeechHealth` and `DesignerHealth` add the servers to your `mbr-health` checks.
