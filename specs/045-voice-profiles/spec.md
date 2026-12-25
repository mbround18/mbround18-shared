# Feature Specification: Voices made from a description

**Feature Branch**: `045-voice-profiles` | **Created**: 2026-12-24 | **Status**: Draft

**Input**: a character's voice can only be one of the speech server's presets, and none of them sounds like a gruff mercenary. For the Redline intro a voice was made by hand from a written description, kept, and used for all 14 lines. "do we have rust crates for generating voice profiles that might be a beneficial crate to have for character developments"

## User stories

1. **P1, describe a voice.** I write what a character sounds like ("low, gravelly, tired, dry") and hear a few different voices reading a line of mine. I keep the one I like.
2. **P1, the same voice everywhere.** The voice I kept says that character's lines in every shot and every film, and sounds like the same person each time.
3. **P1, no copied people.** A voice comes only from words. There is nowhere to give a recording of someone to imitate.
4. **P2, a voice from the character.** With no description, one is suggested from how the character looks and behaves, and I can change it.
5. **P2, presets still work.** Characters and narrators with a preset voice sound as they did, and nothing new has to be installed for them.

### Acceptance

- Given a description, when I ask for voices, then I get as many different samples as I asked for, each reading my line.
- Given a kept voice, when two films use the character, then both use the same kept sample, whatever has changed on the speech server.
- Given a new description for a character, when an old film is opened, then it still has the voice it was made with, and only lines remade after the change use the new one.
- Given no server that can make voices, when I open a character, then presets are offered and the app says what to start to make a new voice.

## Requirements

- **FR-001** `mbr-audiogen`: a port, `VoiceDesigner`, makes a sample from a description, a line to read and a seed. It is object safe and cancellable, with a health check and a conformance suite, like the ports beside it.
- **FR-002** `mbr-audiogen`: a `VoiceProfile` holds the description, the sample, the words in the sample, the seed and the model's name. It can be saved and loaded without loss.
- **FR-003** `mbr-audiogen`: a line can be asked for in a preset or in a `VoiceProfile`. A backend that can't use profiles answers `Unsupported` and never falls back to another voice.
- **FR-004** `mbr-audiogen`: a `VoiceProfile` is made only by a `VoiceDesigner` or by loading a saved one. No constructor takes a recording, and the guide says why.
- **FR-005** `mbr-audiogen`: one adapter for a self-hosted server with an open model that both designs voices and reads in them. `mem` does both for tests. Descriptions and lines are never recorded in telemetry.
- **FR-006** `mbr-storyboard`: a character's voice is a preset's name or a profile, and can be suggested from `looks` and `manner`. Libraries saved before still open.
- **FR-007** Playground: a character has a description of their voice, three samples to choose from, and a "Try a line" box. A kept voice is a revision, like a sheet, so older films keep theirs.
- **FR-008** Playground: a new voice remakes that character's lines and the film, never a picture or a clip.
- **FR-009** Playground: the voice server is an optional compose service, bound to this machine, with a `make` target. It lets go of its graphics memory when it isn't used, because clips need nearly all of it.
- **FR-010** The crate's line "There is no voice cloning, and there won't be: voices are the server's presets" becomes: voices are presets or made from words, never from a recording of a person.

## Success criteria

- **SC-001** From a written description to a kept voice takes under three minutes on the owner's machine, once the model is downloaded.
- **SC-002** Ten lines read in one profile are recognised as one speaker by a speaker-similarity check, with every line closer to the profile than to any other voice in the test set.
- **SC-003** At least 95 % of the words in those lines are heard correctly by a speech recogniser.

## Limits

- A saved profile is a file, and a file can be edited. FR-004 keeps cloning out of the API and the app; it can't stop someone who changes files by hand.
- A description steers a voice, it doesn't fix it: the same words with another seed are another person. That is why the sample is kept.
- Emotion per line, singing, and languages other than English are out of scope.

## Assumptions

- The model is chosen in the plan, after its licence and memory use are checked again. Qwen3-TTS made the Redline voice (its VoiceDesign model, then its Base model reading in the kept sample), so it is the first candidate.
- The model runs in a server of its own. Running it inside a Rust process is left for later, since the crates for it are still early.
