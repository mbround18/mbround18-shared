## Purpose
Keeps characters and places the same across the shots of a film, whoever paints it (spec 043). A `Library { characters, places }` holds each `Character { key, name, kind, looks, moves, manner, voice, sounds, voice_profile, sheet, face, thing }` and `Place { key, name, looks, views: Vec<View { key, name, words, picture }> }`; `check()` says whether one has enough to draw. A `Storyboard { look, music, scenes }` has `Scene { place, light, ambience, shots }` and `Shot { picture, motion, line, speaker, cast, view, close, moment, entry, title, camera, effect }`, all serde (camelCase) with every field optional.

- `Library::painting(look, &scene, &shot) -> Painting { prompt, references }`: names in the shot's words become "the {kind} from image N", characters first and the place last, and `references` holds the pictures in that order.
- `Library::clip(&shot) -> String`: the animator's prompt, with how everyone in it moves and behaves.
- `Character::sheet_prompt(look, from_picture)`, `Character::face_prompt(look, from_picture)` (its picture goes in `face` and is used for shots marked `close`) and `Place::view_prompt(&view, look)`: for the pictures that everything else refers to.
- `Character::voice_prompt()`: what a voice designer (`mbr-audiogen`'s `VoiceDesigner`) is told, from `sounds`, or suggested from `kind`, `looks` and `manner` when that is blank. `voice_profile` is an opaque name for the voice made from it and wins over the preset in `voice`.
- `intro(&character, place, look) -> Storyboard`: a four-shot character intro to edit.
- `Error`: `Unknown`, `Undrawn`, `Crowded` (more than `MAX_CAST`, 3), `TooManyViews` (more than `MAX_VIEWS`, 12), `Blank`. Each names what is missing and can be shown to a person.

## When not to use
- It calls no model and reads no file: pictures are opaque strings for the caller to resolve. Paint with `mbr-imagegen` (`GenerateRequest::with_references`), animate with `mbr-videogen`, cut with `mbr-ffmpeg`.
- Not for painters without reference pictures: the prompt would point at images that aren't there.
- Don't make a second view of a place from the first one's picture; the painter keeps the camera where it was.

## Features
None beyond the default. Builds for wasm32.

## Environment
None.

## Wiring example
```rust
use mbr_storyboard::{Character, Error, Library, intro};

fn orders(who: &Character) -> Result<Vec<(String, Vec<String>)>, Error> {
    let library = Library { characters: vec![who.clone()], ..Library::default() };
    let board = intro(who, None, "Storybook watercolour");
    let scene = &board.scenes[0];
    scene
        .shots
        .iter()
        .map(|shot| library.painting(&board.look, scene, shot))
        .map(|made| made.map(|p| (p.prompt, p.references)))
        .collect()
}
```

## Test adapter
None needed: every function is pure. Build a `Library` by hand and compare the `Painting`; `mbr-imagegen`'s `mem` generator stands in for the painter.
