//! From names to prompts and numbered pictures.
#![allow(clippy::unwrap_used)]

use mbr_storyboard::{
    Ambience, Camera, Character, Effect, Entry, Error, Kind, Library, MAX_VIEWS, Moment, Place,
    Scene, Shot, Storyboard, View, intro,
};

fn who(key: &str, name: &str, kind: &str) -> Character {
    Character {
        key: key.into(),
        name: name.into(),
        kind: kind.into(),
        sheet: Some(format!("{key}.png")),
        ..Character::default()
    }
}

fn view(key: &str, picture: Option<&str>) -> View {
    View {
        key: key.into(),
        name: key.into(),
        words: format!("The {key} of the house"),
        picture: picture.map(Into::into),
    }
}

fn library() -> Library {
    let mut pip = who("pip", "Pip", "orange kobold");
    pip.moves = "quick hops".into();
    pip.manner = "curious, brave".into();
    Library {
        characters: vec![
            pip,
            who("elder", "Pip the Elder", "grey kobold"),
            who("moss", "Moss", "green dragon"),
            who("wolf", "Wolf", "big wolf"),
        ],
        places: vec![Place {
            key: "house".into(),
            name: "Pip's house".into(),
            looks: "Round doors, brown beams".into(),
            views: vec![view("fire", Some("fire.png")), view("door", None)],
        }],
    }
}

fn shot(picture: &str, cast: &[&str]) -> Shot {
    Shot {
        picture: picture.into(),
        cast: cast.iter().map(|&c| c.into()).collect(),
        ..Shot::default()
    }
}

fn home(light: &str) -> Scene {
    Scene {
        place: Some("house".into()),
        light: light.into(),
        ..Scene::default()
    }
}

#[test]
fn names_become_numbered_pictures_with_the_place_last() {
    let made = library()
        .painting(
            "Watercolour",
            &home("night"),
            &shot("Pip hugs Moss. Then Pip waves", &["pip", "moss"]),
        )
        .unwrap();
    assert_eq!(made.references, ["pip.png", "moss.png", "fire.png"]);
    assert_eq!(
        made.prompt,
        "The orange kobold from image 1 hugs the green dragon from image 2. Then the orange \
         kobold waves. It happens in the place from image 3. Keep that place exactly the same: \
         the same things in the same positions. The light: night. Watercolour."
    );
}

#[test]
fn the_same_house_is_used_before_and_after_the_forest() {
    let library = library();
    let paint = |scene: &Scene| {
        library
            .painting("", scene, &shot("Pip rests", &["pip"]))
            .unwrap()
    };
    let (before, forest, after) = (
        paint(&home("morning")),
        paint(&Scene::default()),
        paint(&home("night")),
    );
    assert_eq!(before.references, after.references);
    assert_eq!(forest.references, ["pip.png"]);
}

#[test]
fn whoever_is_alone_in_a_place_is_there_once() {
    let library = library();
    let paint = |scene: &Scene, cast: &[&str]| {
        library
            .painting("Ink", scene, &shot("Pip rests", cast))
            .unwrap()
            .prompt
    };
    let once = "There is exactly one orange kobold in the picture; the rest of the place is empty.";
    assert!(paint(&home(""), &["pip"]).ends_with(&format!("Ink. {once}")));
    assert!(!paint(&home(""), &["pip", "moss"]).contains("exactly one"));
    assert!(!paint(&Scene::default(), &["pip"]).contains("exactly one"));
}

#[test]
fn only_whole_names_are_replaced_and_the_longest_wins() {
    let made = library()
        .painting(
            "",
            &Scene::default(),
            &shot(
                "Pip's pipe and Pippin meet Pip the Elder",
                &["pip", "elder", "pip"],
            ),
        )
        .unwrap();
    assert_eq!(
        made.prompt,
        "The orange kobold's pipe and Pippin meet the grey kobold from image 2. \
         The orange kobold is the one from image 1."
    );
    assert_eq!(made.references, ["pip.png", "elder.png"]);
}

#[test]
fn a_close_up_blurs_the_place() {
    let mut close = shot("Pip smiles", &["pip"]);
    close.close = true;
    let made = library().painting("", &home(""), &close).unwrap();
    assert_eq!(
        made.prompt,
        "Close-up. The orange kobold from image 1 smiles. Behind, out of focus, is the place \
         from image 2."
    );
}

#[test]
fn a_face_is_shown_beside_the_sheet_while_there_is_room() {
    let mut library = library();
    for who in &mut library.characters {
        who.face = Some(format!("{}-face.png", who.key));
    }
    let made = library
        .painting(
            "",
            &Scene::default(),
            &shot("Pip meets Moss", &["pip", "moss"]),
        )
        .unwrap();
    assert_eq!(
        made.references,
        ["pip.png", "pip-face.png", "moss.png", "moss-face.png"]
    );
    assert_eq!(
        made.prompt,
        "The orange kobold from image 1, with the face from image 2, meets the green dragon from \
         image 3, with the face from image 4."
    );

    // Four pictures at most, and the sheets and the place come first.
    let three = shot("They rest", &["pip", "moss", "wolf"]);
    let made = library.painting("", &home(""), &three).unwrap();
    assert_eq!(
        made.references,
        ["pip.png", "moss.png", "wolf.png", "fire.png"]
    );
    let two = shot("They rest", &["pip", "moss"]);
    let made = library.painting("", &home(""), &two).unwrap();
    assert_eq!(
        made.references,
        ["pip.png", "pip-face.png", "moss.png", "fire.png"]
    );
    assert!(made.prompt.contains("the place from image 4"));
    assert!(
        made.prompt
            .contains("is the one from image 1, with the face from image 2.")
    );

    // A thing has no face, and a close-up is the face already.
    library.characters[0].thing = true;
    let paint = |shot: &Shot| library.painting("", &Scene::default(), shot).unwrap();
    assert_eq!(paint(&shot("Pip", &["pip"])).references, ["pip.png"]);
    let mut close = shot("Moss", &["moss"]);
    close.close = true;
    assert_eq!(paint(&close).references, ["moss-face.png"]);
}

#[test]
fn clips_carry_how_someone_moves() {
    let mut moving = shot("", &["pip"]);
    moving.motion = "Pip jumps".into();
    assert_eq!(
        library().clip(&moving).unwrap(),
        "The orange kobold jumps. The orange kobold: quick hops; curious, brave."
    );
}

#[test]
fn what_is_missing_is_named() {
    let library = library();
    let fails = |scene: &Scene, shot: &Shot| library.painting("", scene, shot).unwrap_err();
    let nobody = shot("x", &["nobody"]);
    assert_eq!(
        fails(&Scene::default(), &nobody),
        Error::Unknown {
            kind: Kind::Character,
            key: "nobody".into()
        }
    );
    let mut door = shot("x", &[]);
    door.view = Some("door".into());
    assert_eq!(
        fails(&home(""), &door).to_string(),
        "the view “Pip's house, door” has no picture yet"
    );
    door.view = Some("roof".into());
    assert_eq!(
        fails(&home(""), &door).to_string(),
        "there is no view “roof”"
    );
    let crowd = shot("x", &["pip", "elder", "moss", "wolf"]);
    assert_eq!(fails(&Scene::default(), &crowd), Error::Crowded(4));
}

#[test]
fn only_what_can_be_drawn_is_kept() {
    assert_eq!(who("a", "A", "cat").check(), Ok(()));
    assert_eq!(
        who("a", "A", " ").check().unwrap_err().to_string(),
        "the character needs its kind"
    );
    let mut house = library().places.remove(0);
    assert_eq!(house.check(), Ok(()));
    house.views = vec![view("v", None); MAX_VIEWS + 1];
    assert_eq!(house.check(), Err(Error::TooManyViews(MAX_VIEWS + 1)));
}

#[test]
fn sheets_and_views_ask_for_a_clean_frame() {
    let library = library();
    let sheet = library.characters[0].sheet_prompt("Ink", true);
    assert!(sheet.contains("the orange kobold from image 1"), "{sheet}");
    assert!(sheet.contains("no border"), "{sheet}");
    assert!(
        !library.characters[0]
            .sheet_prompt("", false)
            .contains("image 1")
    );
    let house = &library.places[0];
    let door = house.view_prompt(&house.views[1], "Ink");
    assert!(
        door.starts_with("The door of the house. Round doors, brown beams. Nobody is there. Ink."),
        "{door}"
    );
}

#[test]
fn an_intro_can_be_painted_and_lands_one_hit_with_the_name() {
    let library = library();
    let board = intro(&library.characters[0], Some("house"), "Ink");
    let scene = &board.scenes[0];
    for shot in &scene.shots {
        let made = library.painting(&board.look, scene, shot).unwrap();
        assert_eq!(made.references, ["pip.png", "fire.png"]);
        assert!(!made.prompt.contains("Pip"), "{}", made.prompt);
        library.clip(shot).unwrap();
    }
    let hits: Vec<_> = scene
        .shots
        .iter()
        .filter(|s| s.moment == Moment::Hit)
        .map(|s| s.title.as_str())
        .collect();
    assert_eq!(hits, ["Pip"]);
    let json = serde_json::to_string(&board).unwrap();
    assert_eq!(serde_json::from_str::<Storyboard>(&json).unwrap(), board);
}

#[test]
fn a_storyboard_reads_with_most_of_it_left_out() {
    let board: Storyboard =
        serde_json::from_str(r#"{"scenes":[{"shots":[{"picture":"a door"}]}]}"#).unwrap();
    assert_eq!(board.scenes[0].shots[0], shot("a door", &[]));
}

#[test]
fn a_close_up_is_made_from_the_face_when_there_is_one() {
    let mut library = library();
    library.characters[0].face = Some("pip-face.png".into());
    let mut near = shot("Pip smiles", &["pip", "moss"]);
    let paint = |shot: &Shot| {
        let made = library.painting("", &Scene::default(), shot).unwrap();
        made.references
    };
    assert_eq!(paint(&near), ["pip.png", "pip-face.png", "moss.png"]);
    near.close = true;
    assert_eq!(paint(&near), ["pip-face.png", "moss.png"]);
}

#[test]
fn a_thing_gets_a_sheet_of_its_own_kind() {
    let mut van = who("van", "The van", "armoured delivery van");
    van.thing = true;
    let sheet = van.sheet_prompt("Ink", false);
    assert!(
        sheet.starts_with("Reference sheet of one armoured delivery van"),
        "{sheet}"
    );
    assert!(!sheet.contains("face"), "{sheet}");
    assert!(!van.face_prompt("Ink", true).contains("shoulders"));
    let face = who("a", "A", "cat").face_prompt("Ink", true);
    assert!(
        face.starts_with("Portrait of the cat from image 1, head and shoulders"),
        "{face}"
    );
}

#[test]
fn camera_and_sounds_are_plain_words() {
    let words =
        r#"{"ambience":"rain","shots":[{"camera":"push-in","effect":"click","entry":"whip"}]}"#;
    let scene: Scene = serde_json::from_str(words).unwrap();
    let shot = &scene.shots[0];
    assert_eq!(scene.ambience, Ambience::Rain);
    assert_eq!(
        (shot.camera, shot.effect, shot.entry),
        (Camera::PushIn, Effect::Click, Entry::Whip)
    );
}

#[test]
fn a_voice_is_described_or_suggested() {
    let mut who = Character {
        kind: "old dwarf ".into(),
        looks: "Broad, scarred".into(),
        manner: "gruff, dry".into(),
        ..Character::default()
    };
    assert_eq!(
        who.voice_prompt(),
        "The voice of this old dwarf. Broad, scarred. gruff, dry. Their build, age and temper \
         can be heard in it."
    );
    who.sounds = " Low and gravelly ".into();
    assert_eq!(who.voice_prompt(), "Low and gravelly.");
}

#[test]
fn a_character_saved_before_voices_could_be_made_still_opens() {
    let old: Character =
        serde_json::from_str(r#"{"key":"pip","name":"Pip","kind":"kobold","voice":"bm_fable"}"#)
            .unwrap();
    assert_eq!((old.voice.as_str(), old.voice_profile), ("bm_fable", None));
}
