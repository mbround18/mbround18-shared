# Feature Specification: Camera moves, better reference pictures and sound effects

**Feature Branch**: `044-camera-sheets-effects` | **Created**: 2026-12-24 | **Status**: Draft

**Input**: the owner's 35 s character intro (Redline) could not be made well: details of the face and arm changed from shot to shot, the van was a different van each time, the video model ignored camera directions, and there was no rain, engine or click to hear. "you implement the suggested fixes"

## User stories

1. **P1, details that hold.** A character has a face picture as well as a sheet, and close-ups are made from it, so an eye or a scar stays on its side.
2. **P1, things that stay the same.** A van or a sword is kept in the library like a character, with a sheet of its own.
3. **P1, a moving camera.** A shot can push in, pull out, pan or tilt, and a cut can be a whip-pan, whatever the video model did.
4. **P1, sound effects.** A scene has a background sound and a shot can start with an effect.
5. **P2, my own voice.** A line of the film can be a recording instead of the narrator, and the words stay with it.

## Requirements

- **FR-001** `mbr-storyboard`: `Shot.camera`, `Shot.effect`, `Entry::Whip` and `Scene.ambience`, all optional and written as plain words (`"push-in"`).
- **FR-002** `mbr-storyboard`: `Character.face` is the reference for shots marked `close`; without one the sheet is used. `Character.thing` asks for a sheet without a face, clothes or people.
- **FR-003** `mbr-ffmpeg`: `Cut.camera` and `Entry::Whip`. Neither changes when a clip starts or how long it is, and slow moves don't tremble.
- **FR-004** `mbr-ffmpeg`: `Soundtrack.ambience` and `Soundtrack.effects` are made by ffmpeg, so there is no file to license, and are the same every time. Ambience dips under lines with the music.
- **FR-005** Playground: all of it can be set in the storyboard and the library, and the planner may use it. Older runs and storyboards still open.
- **FR-006** Changing a camera move or a sound remakes only the film, never a picture or a clip.

## Limits

- Camera moves crop the picture by up to 14 %, so very large moves aren't offered.
- Effects are synthesised, and an engine is an engine, not a particular van.
