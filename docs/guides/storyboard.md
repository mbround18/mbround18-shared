# Characters and places that stay the same

A picture model forgets everything between pictures. Describe a kobold in ten shots with the same
words and you get ten kobolds. `mbr-storyboard` fixes that with reference pictures: draw each
character and place once, keep the picture you like, and make every shot from it.

The crate holds the data and writes the prompts. It calls no model, so it works with any painter
that takes numbered reference pictures, on a server or in a page.

## 1. Describe a character

```rust
use mbr_storyboard::Character;

let pip = Character {
    key: "pip".into(),
    name: "Pip".into(),
    kind: "small orange kobold with a blue scarf".into(),
    looks: "round belly, big ears, brown hands".into(),
    moves: "quick hops, tail always swishing".into(),
    manner: "curious, brave, easily startled".into(),
    voice: "bm_fable".into(),
    ..Character::default()
};
let prompt = pip.sheet_prompt("Storybook watercolour", false);
```

`kind` matters most. A painter doesn't know who Pip is, so every "Pip" in a shot is replaced by
the kind. Give two characters in one film different kinds.

Paint the prompt, and put the picture you like in `sheet`: a file name, a URL, an id, anything you
can find it by. To start from a picture you already have, send it as the first reference and pass
`true`.

For close-ups, paint `pip.face_prompt(look, true)` from the sheet and put the result in `face`.
Shots marked `close` are painted from it, so a scar or a glowing eye stays on its side. Other
shots show the painter the sheet and the face, in the order of `cast`, as long as that makes no
more than four pictures with the place.

A van or a sword that comes back is a `Character` too, with `thing: true`: its sheet has no face
or clothes in it, and it goes in a shot's `cast` like anyone else.

`voice` is a preset of your narrator. To give someone a voice of their own, say how they sound in
`sounds` and pass `pip.voice_prompt()` to a voice designer (see [audiogen](audiogen.md)); with
`sounds` blank it suggests one from the kind, looks and manner. Put a name for the voice you keep
in `voice_profile`. It says their lines instead of the preset.

## 2. Describe a place

A `Place` has looks that all of it shares and up to 12 views, one for each camera position a film
uses: the fireplace, the door, the outside. Paint each view with `place.view_prompt(&view, look)`
and **no** reference picture. These models keep the camera angle of what they are shown, so the
other side of a room has to be painted fresh. Two views agree in style and materials, not in every
object.

## 3. Paint the shots

```rust
use mbr_storyboard::{Library, Scene, Shot};

fn order(library: &Library) -> Result<(), mbr_storyboard::Error> {
    let scene = Scene { place: Some("house".into()), light: "late at night".into(), ..Scene::default() };
    let shot = Shot { picture: "Pip walks in, muddy.".into(), cast: vec!["pip".into()], ..Shot::default() };
    let painting = library.painting("Storybook watercolour", &scene, &shot)?;
    // painting.prompt      "The small orange kobold … from image 1 walks in, muddy. It happens in the place from image 2 …"
    // painting.references  Pip's sheet, then the house
    Ok(())
}
```

Send both to `mbr-imagegen`'s `SdServer` ([Drawing from reference pictures](imagegen.md#drawing-from-reference-pictures)).
The house is the same picture before and after a trip to the forest; only `light` changes.

`library.clip(&shot)` gives the animator's prompt: the motion, then how everyone in the shot moves
and carries themselves.

## 4. Start from a template

`intro(&pip, Some("house"), look)` is a character intro of about 15 seconds: out of the dark, what
they are like, one big hit with their name on it, and a last look. Edit it like any storyboard.

`Moment`, `Entry`, `Camera`, `Effect`, `Ambience` and `title` are instructions for whoever cuts the
film. Animators mostly ignore what a prompt says about the camera, so move it in the cut. With
`mbr-ffmpeg` they become fields of `Cut` and `Soundtrack` ([Cutting clips together](media.md#cutting-clips-together)).

The [playground](playground.md) does all of this in a page.
