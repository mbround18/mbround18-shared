# mbr-storyboard

Characters and places that stay the same from shot to shot: turns a storyboard into prompts and numbered reference pictures for any painter that takes them. Pure, and builds for wasm32.

```rust
use mbr_storyboard::{Character, Library, Scene, Shot};

# fn main() -> Result<(), mbr_storyboard::Error> {
let library = Library {
    characters: vec![Character {
        key: "pip".into(),
        name: "Pip".into(),
        kind: "orange kobold".into(),
        sheet: Some("pip-sheet.png".into()),
        ..Character::default()
    }],
    ..Library::default()
};
let shot = Shot {
    picture: "Pip climbs a tree.".into(),
    cast: vec!["pip".into()],
    ..Shot::default()
};
let order = library.painting("Watercolour", &Scene::default(), &shot)?;
assert_eq!(order.prompt, "The orange kobold from image 1 climbs a tree. Watercolour.");
assert_eq!(order.references, ["pip-sheet.png"]);
# Ok(())
# }
```

See [`llms.md`](llms.md) and [`docs/guides/storyboard.md`](../../docs/guides/storyboard.md).
