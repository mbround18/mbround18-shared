# Feature Specification: Cast, places and scenes

**Feature Branch**: `043-cast-and-places` | **Created**: 2026-12-24 | **Status**: Draft

**Input**: "build more generic tools to support static character persistence and storyboarding … so if we were to generate a 10 minute or 3 minute or maybe in the future a full length anime episode we could know how a character moves, feels, sounds, looks, operates and the same scaffold tooling could be for scenes and places so if you go from someone's house out to the forest to fight and come back the house would generate the same between scenes"

## User stories

1. **P1, a character that stays the same.** I describe a character once: looks, how they move, how they behave, their voice. The app draws a reference sheet; when I like it I keep it. Every shot that names them shows that character, moving and talking the way I said.
2. **P1, a place that stays the same.** I save a house with one or more views of it. A film that leaves the house for the forest and comes back shows the same house, even if it is now night.
3. **P1, scenes.** A storyboard is made of scenes. A scene says where it is and what the light is; its shots say who is in them and what happens.
4. **P2, impact.** A shot can land a hit (flash, shake and a boom), run in slow motion, come in from black or dissolve, and carry a title.
5. **P2, character intro.** From a kept character I get a ready-made intro of about 15 s to edit and run.
6. **P2, long films.** Changing one shot of a long film remakes that shot only.
7. **P3, other projects.** The model of cast, places and shots, and how it becomes prompts and reference pictures, is a library with no server, model or file system in it.

## Requirements

### Library (`mbr-storyboard`)

- **FR-001** Characters have a key, a name, looks, movement, manner, a voice and a sheet picture. Places have a key, a name, looks and up to 12 views, each with its own words and picture. Pictures are named by opaque strings; the library never reads one.
- **FR-002** A shot naming characters, a place's view, a light and an optional close-up becomes one painting order: a prompt that ties each person and place to its numbered reference, and the references in that order.
- **FR-003** A missing character, place, view or picture is a typed error naming it. At most 3 characters are in one shot.
- **FR-004** A shot's clip prompt carries the movement and manner of whoever is in it.
- **FR-005** Orders for a character sheet and for a place's view come from the same library. A view is painted from words without the other views: tests showed that a reference picture fixes the camera angle.
- **FR-006** It builds for `wasm32-unknown-unknown`.

### Pictures from references (`mbr-imagegen`)

- **FR-007** A picture request can carry reference pictures. Adapters that can't use them refuse the request instead of ignoring them.
- **FR-008** A new adapter speaks to `sd-server` of stable-diffusion.cpp. It cancels the server's job when the caller cancels, times out or goes away, and its errors and logs never contain the prompt, the pictures or the address.

### Film (`mbr-ffmpeg`)

- **FR-009** Each clip in a joined film can be slowed down, hit, held, titled, faded in from black or white, or dissolved into. Transitions never change when a later clip starts.
- **FR-010** Hits come with a boom made by ffmpeg itself, so there is no sound file to license.

### Playground

- **FR-011** Characters and places are kept on the server across restarts and storyboards. Saving makes a new revision and older runs keep the one they used; removing hides and never deletes.
- **FR-012** A step names the revision it used, so only shots whose character, place, words or settings changed are remade.
- **FR-013** The storyboard planner knows the kept cast and places and uses them by key.
- **FR-014** A storyboard holds up to 160 shots.
- **FR-015** The picture model runs with `make playground-image`: pinned image, pinned and checksummed downloads.

## Limits

- One tune plays through the whole film; music per scene comes later.
- Two views of a place agree in their words and style, not in every object.
- Voices are the narrator's preset voices; no real person's voice is copied.
- Lips don't move with the words.
