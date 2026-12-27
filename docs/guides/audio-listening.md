# Listening to what a program plays

An agent can start a sound but can't hear it. `mbr-audiotap` listens to one program for a few seconds and measures what came out, and the `audioops` MCP server gives that to an agent. It needs Linux with PipeWire.

## Give it to an agent

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared audioops
claude mcp add audioops -- audioops
```

Each session starts its own small server over stdio, and there is nothing to keep running. Any number can listen at once, to the same program or different ones, without changing what you hear.

Then ask for what you want to know: "play the tavern music and check that it's really playing". The agent uses:

- **`list_streams`** to see which programs have a sound open.
- **`listen`** to describe a sound: silent or not, how loud, its strongest pitches, sudden hits, distortion. With `spectrogram: true` it also gets a picture.
- **`compare`** to check that it is a given file. It works from any point in the file, looped, and at any volume.
- **`analyse_file`** to describe a file without playing it.

The program is named by `pid` (its child processes count), by `app`, or by a `stream` number from the list. If an app plays several sounds at once, the answer lists them so the agent can pick one.

## When nothing is heard

| Answer | Meaning |
|---|---|
| has no sound output | The program isn't running, or hasn't opened a sound yet |
| is not playing | Its sound is open but stopped or paused |
| is muted | It plays, but its own volume is off in the mixer |
| only silence | It plays, and what it plays is silent |
| the speakers are muted | The program is fine, and the device is off |

## Privacy

- Only what programs play can be heard. Microphones and whole devices never are, even if the program quits partway.
- One program at a time, for 30 seconds at most.
- Sound stays in memory. Nothing is saved or transcribed.
- Call apps such as Discord, Zoom and Teams are refused, and so is any app with a microphone open, such as a browser in a meeting.

To allow such an app, you name it when you start the server; the agent can't.

```sh
claude mcp add audioops -- audioops --allow-app Discord
```

## Reading a comparison

`score` runs from 0 to 1. From 0.5 the answer is `same`, from 0.3 `unsure`, and below that `different`. Other sounds in the same app lower it. A longer listen makes it surer.

It recognises a recording, not a song: a cover, another speed or heavy effects won't match. One steady tone matches any other of the same pitch.

## Known limits

- A sandboxed app (Flatpak) can't be found by `pid`; use `app` or `stream`.
- A browser plays every tab through one process. Pick the tab by its stream and title.
- There is no adapter for macOS or Windows. One would implement `AudioTap`.

## In your own tests

Use the crate directly; [its notes](../../crates/mbr-audiotap/llms.md) have the API. `MemTap` stands in for the sound server, so most tests need none.
