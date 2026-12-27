# mbr-audiotap

Listens to what one program is playing, for a few seconds, and says what it heard: whether there was sound at all, how loud, which pitches, and whether it was the file you expected. For tests and agents that start a sound and need to know it came out.

```rust
use std::time::Duration;
use mbr_audiotap::{MemTap, Policy, Samples, State, Stream, Target, Verdict, analyse, compare, listen};

# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<(), mbr_audiotap::Error> {
// A 440 Hz tone at half volume, and a program playing it. With PipeWire: `let tap = PipeWire;`
let tone: Vec<f32> = (0..96_000).map(|i| 0.5 * (i as f32 * 440.0 * 6.283_185_5 / 48_000.0).sin()).collect();
let stream = Stream { id: 7, pid: Some(4242), app: "Player".into(), state: State::Running, volume: 100, ..Stream::default() };
let tap = MemTap::default().with(stream, Samples::new(48_000, tone.clone()));

let heard = listen(&tap, &Policy::default(), &Target::Pid(4242), Duration::from_secs(1)).await?;
let sound = analyse(&heard.samples);
assert!(!sound.silent);
assert!((sound.pitches[0].hz - 440.0).abs() < 2.0);

let same = compare(&heard.samples, &Samples::new(48_000, tone))?;
assert_eq!(same.verdict, Verdict::Same);
# Ok(())
# }
```

## What it won't do

- **Record anything but one program's output.** Microphones and whole devices are never recorded, even when the program quits partway.
- **Record calls.** Voice-call apps, and any app with a microphone open, are refused unless you allow them with `Policy::allow`.
- **Keep anything.** Sound stays in memory, 30 seconds at most.

## Features

| Feature | Adds |
|---|---|
| `pipewire` | `PipeWire`, for Linux; needs `pw-dump` and `pw-record` |
| `spectrogram` | `spectrogram_png` |
| `mem` | `MemTap`, for tests |

The [audio listening guide](../../docs/guides/audio-listening.md) has the MCP server built on this and how to read the results.
