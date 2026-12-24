# Feature Specification: Soundtrack and narrator

**Feature Branch**: `042-soundtrack` | **Created**: 2026-12-23 | **Status**: Draft

**Input**: "how do we get audio and music into it?"

## User stories

1. **My own music (P1).** Drop an audio file on a storyboard and the film plays with it, faded in and out and cut or repeated to fit.
2. **Made music (P2).** Describe a mood and a local model writes an instrumental piece for the film.
3. **A narrator (P2).** Give any shot a line. A chosen voice reads it over that shot and the music dips underneath.
4. **Planned sound (P3).** The storyboard plan also suggests a mood and a line for each shot; all of them can be edited or left out.
5. **Change only the sound (P1).** Changing the music or a line never makes a clip again.

## Requirements

- **FR-001** Mixing lives in `mbr-ffmpeg`: a silent film plus an optional music bed and lines at given times become one film with sound. The video is copied, not encoded again.
- **FR-002** The music is brought to an even level, trimmed or repeated to the film's length, faded at both ends, and lowered while someone speaks.
- **FR-003** A shot whose line is longer than its clip holds its last frame until the line is over.
- **FR-004** `mbr-audiogen` is the port for making sound: one for music, one for speech, with the same error codes as the other generation crates, an in-memory generator and a conformance suite.
- **FR-005** Its adapters talk to local servers: ACE-Step 1.5 (`acestep.cpp`) for music, and any server with the OpenAI speech API (Kokoro) for voices.
- **FR-006** New playground steps: `sound` (an uploaded file), `music` and `voice`. `film` takes music and lines.
- **FR-007** An upload is checked to be audio before it is kept, is at most 100 MB, and is only ever addressed by a name the server chose.
- **FR-008** The narrator runs on the CPU. The composer takes the graphics card only while it works.
- **FR-009** Storyboards and runs saved before this feature still open.

## Limits

- Preset voices only. There is no voice cloning, on purpose.
- Music is instrumental, 10 seconds to 10 minutes. The same seed doesn't give the same tune, because the model's planning step can't be seeded.
- No sound effects: the good models don't allow commercial use.
