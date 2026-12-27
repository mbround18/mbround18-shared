## Purpose
Hear what one program plays, bounded and in memory, and measure it.

- **Port:** `AudioTap { streams(), record(&Permit, Duration), parent_of(pid) }`. `PipeWire` (feature `pipewire`) runs `pw-dump` and `pw-record`; `MemTap` (feature `mem`) is scripted.
- **`listen(&tap, &Policy, &Target, Duration) -> Heard { stream, samples, ended_early }`** is the way in. `Target::{Pid(u32), Stream(u64), App(String)}`; a pid includes its child processes, an app matches its name, program or sandbox id in any case. At most `MAX_LISTEN` (30 s).
- **Why nothing was heard** is an `Error`: `NotFound`, `NotPlaying { state }`, `Muted`, `Ambiguous { streams }`, `Refused`, `Gone`, `Length`, `Backend`. A stream playing silence is `Ok`, and `analyse` says `silent`.
- **`Policy::default()`** refuses `CALL_APPS` and any app with an input open (`Stream::uses_input`). `.allow("Discord")` lifts that for one app. `record` takes a `Permit`, and only `Policy::choose` makes one.
- **`analyse(&Samples) -> Analysis`**: `silent`, `peak_dbfs`, `rms_dbfs`, `loudness_lufs` (EBU R 128, needs 0.4 s), `clipped_samples`, `pitches` (`from`, `to`, `hz`, `share`), `bands` in percent, `rises` in seconds.
- **`compare(&capture, &reference) -> Comparison { verdict: Same | Unsure | Different, score, reference_at, heard_at }`**. Rates must be multiples of `COMPARE_RATE` (8000).
- **`spectrogram_png(&Samples)`** (feature `spectrogram`): at most 800 by 256 pixels.

## When not to use
- Do not use it to record for keeping, or to transcribe; it is for checking that sound comes out.
- Do not offer `Policy::allow` as a tool parameter. The person who sets the server up decides, not the agent.
- Do not call `compare` or `analyse` on long sounds from an async task; use `spawn_blocking`.
- Do not read files with it. `mbr-ffmpeg`'s `Ffmpeg::decode_sound(path, rate, longest)` gives samples for `Samples::new`.
- Do not expect a match for another performance, another speed, or heavy effects. A steady tone matches any other of the same pitch.

## Features
- default: the port, policy, analysis and comparison; no sound server needed.
- `pipewire`: the Linux adapter. `spectrogram`: PNG output. `mem`: `MemTap`. `integration`: tests against the real PipeWire.

## Environment
None. `pw-dump` and `pw-record` come from `PATH`; `XDG_RUNTIME_DIR` must point at the person's session, as it does in a terminal.

## Wiring example
```rust
use std::{path::Path, time::Duration};
use mbr_audiotap::{COMPARE_RATE, PipeWire, Policy, Samples, Target, analyse, compare, listen};

let policy = Policy::default();
let heard = listen(&PipeWire, &policy, &Target::Pid(4242), Duration::from_secs(5)).await?;
println!("{:?}", analyse(&heard.samples));

let file = mbr_ffmpeg::Ffmpeg::default()
    .decode_sound(Path::new("/music/tavern.ogg"), COMPARE_RATE, Duration::from_secs(1800))
    .await?;
let same = compare(&heard.samples, &Samples::new(COMPARE_RATE, file))?;
println!("{:?} at {:?}", same.verdict, same.reference_at);
```

## Test adapter
`MemTap::default().with(stream, samples).with_child(parent, child)`. Build streams with `Stream { id: 7, state: State::Running, volume: 100, ..Stream::default() }`; the default is idle at volume 0.
