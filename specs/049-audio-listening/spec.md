# Feature Specification: Listening to what a program plays

**Feature Branch**: `049-audiotap` | **Created**: 2026-12-27 | **Status**: Implemented

**Input**: from the Foundry VTT MCP project, approved by the owner: an agent can start a sound, but can't tell whether it is audible. Put it in the shared packages, with an MCP server that speaks stdio.

## User stories

1. **P1.** My agent plays a sound in an app, listens to that app for a few seconds, and tells me whether sound came out, how loud, and what it was like.
2. **P1.** My agent checks that what is playing is the file it meant to play, even when it started partway through.
3. **P2.** When nothing is heard, I learn why: no such program, nothing playing, muted, or playing silence.
4. **P2.** Several agents listen at the same time, each with its own server, without disturbing each other or what I hear.

## Requirements

- **FR-001** `mbr-audiotap` has a port, `AudioTap`, with a PipeWire adapter (Linux). Analysis and comparison are pure and need no sound server.
- **FR-002** Listing gives each output stream's id, process, app, title, state, volume and mute, and its device with its own volume and mute.
- **FR-003** A target is one process (children included), one stream or one app. When it fits several playing streams, the answer lists them instead of choosing.
- **FR-004** Analysis gives: silent or not, peak, RMS, loudness (EBU R 128), the strongest pitch over time, energy per band, sudden rises and clipping.
- **FR-005** Comparison gives a score, a verdict and the position in the file.
- **FR-006** `apps/audioops` is a stdio MCP server with `list_streams`, `listen`, `compare` and `analyse_file`. Answers are one plain sentence and short numbers; a spectrogram picture is optional.

### Privacy

- **FR-010** Only what programs play can be recorded. Microphones, other inputs and whole-device output never are, including when the target quits partway.
- **FR-011** A target must be named. There is no "record everything".
- **FR-012** One listen lasts 30 seconds at most.
- **FR-013** Sound stays in memory. Nothing is written to disk and nothing is transcribed.
- **FR-014** Voice-call apps, and any app using a microphone at the time, are refused unless the person who set up the server allowed them by name. The agent can't allow them itself.

## Success criteria

- **SC-001** With two processes playing different tones, listening to one reports only its tone. Several listeners at once each hear their own target.
- **SC-002** An unknown process, a stopped stream, a muted stream and a silent one give four different answers.
- **SC-003** A capture matches the file it came from, started partway, and doesn't match another file.
- **SC-004** The tests need no sound server. The ones that use a real one skip when it is missing, and make no sound in the room.

## Limits

- macOS and Windows have no adapter yet.
- A sandboxed app (Flatpak) reports a process number that means nothing outside its sandbox, so it is found by app name or stream only.
- A browser plays every tab through one process. Tabs are told apart by stream and title, when the browser gives one.
- Comparison expects the same recording at the same speed. Any steady tone matches another of the same pitch.
