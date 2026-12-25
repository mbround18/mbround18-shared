//! Turning an idea into a storyboard: what the language model is asked, and reading its answer.

use std::fmt::Write as _;

use mbr_storyboard::{Library, MAX_CAST, Place, Scene, Shot, Storyboard};
use mbr_svggen::{LanguageModel, Message};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::pipeline::MAX_TITLE;

/// Most shots in a storyboard.
pub const MAX_SHOTS: u32 = 24;

const SYSTEM: &str = "You plan short animated films as storyboards. Answer with one JSON object \
    and nothing else: {\"look\": string, \"music\": string, \"scenes\": [{\"place\": string, \
    \"light\": string, \"shots\": [{\"picture\": string, \"motion\": string, \"line\": string, \
    \"speaker\": string, \"cast\": [string], \"view\": string, \"close\": boolean, \
    \"camera\": string, \"moment\": string, \"entry\": string, \"effect\": string, \
    \"title\": string}], \"ambience\": string}]}. \
    A scene is one or more shots in one place and one light; start a new scene when either \
    changes, and going back somewhere is a new scene with the same place. \
    The painter and the animator see one shot at a time and remember nothing, so: \
    \"look\" is under 30 words and is added to every picture. It is only the art style, the \
    colours and the mood; it never mentions a character, a place or a thing. Name a kind of \
    film (\"anime film still\"), not paint or paper, which leaves ragged white edges. \
    \"light\" is under 15 words: the time of day, the light and the weather. \
    \"picture\" is under 80 words and describes the first frame of the shot: the framing, the \
    place, and only who is visible. Unless they are in the library, describe each visible \
    character in full every time, with exactly the same words in every shot (species, size, \
    colours, clothing), because a name alone means nothing to the painter. Don't mention anyone \
    who is out of sight, what happened before, or words on screen. \
    \"motion\" is under 30 words: one simple movement that fits in a few seconds. Unless they are in the library, call whoever moves by their looks (\"the \
    tiny orange kobold in a blue scarf\"), never by name or \"he\". Everyone stays in view: \
    nobody walks out of the picture or into it, and the camera isn't mentioned here. Vary the \
    framing between wide, medium and close. \
    \"camera\" is \"push-in\", \"pull-out\", \"pan-left\", \"pan-right\", \"tilt-up\", \
    \"tilt-down\" or \"still\". Vary it from shot to shot and rarely choose \"still\". \
    \"ambience\" is what is heard all through the scene: \"rain\", \"wind\", \"fire\", \
    \"engine\", \"hum\" (a machine room or neon light) or \"none\". \
    \"effect\" is a sound as the shot starts, only when something in it makes that sound: \
    \"click\", \"whoosh\", \"engine\", \"beep\", \"thunder\" or, mostly, \"none\". \
    \"line\" is what is said over the shot: one plain sentence of 5 to 10 words that \
    moves the story on instead of describing the picture. Names and \"he\" or \"she\" are fine \
    here, and read one after another the lines make a complete little story. \
    \"moment\" is \"hit\" for the one or two big impacts of the film, \"slow\" for a rare moment \
    in slow motion, and otherwise \"none\". \"entry\" is \"black\" for the first shot and after a \
    jump in time, \"dissolve\" for a gentle change of scene, \"whip\" for a fast, energetic jump to another \
    place, and otherwise \"cut\". \
    \"title\" is a name or at most five words to show over the shot, and almost always empty. \
    \"music\" is under 20 words: the instruments, tempo and mood of one instrumental piece for \
    the whole film. The shots together tell the story from beginning to end.";

const NO_LIBRARY: &str = "The library is empty: \"place\", \"view\" and \"speaker\" are always \
    empty strings, \"cast\" is always [] and \"close\" is always false.";

const WITH_LIBRARY: &str = "The library holds characters, things (a vehicle, a sword) and places the \
    painter already has pictures of. Things go in \"cast\" like characters. Use one only when the idea names it or clearly means it. For these characters, \
    put their exact name in \"cast\" of every shot they are visible in, call them by name in \
    \"picture\" and \"motion\", and don't describe their looks or clothes. For these places, put \
    the exact name in \"place\" and one of its views in \"view\", and only say in \"picture\" \
    where in it people are. \"close\" is true when one face fills the frame. \"speaker\" is the \
    exact name of a library character who says the line aloud, and empty for the storyteller. \
    Everything else is described in words, with \"cast\", \"place\" and \"view\" left empty.";

/// What the model is told about the characters and places that are kept.
fn system(library: &Library) -> String {
    if library.characters.is_empty() && library.places.is_empty() {
        return format!("{SYSTEM} {NO_LIBRARY}");
    }
    let mut words = format!("{SYSTEM} {WITH_LIBRARY}\n");
    for who in &library.characters {
        let (name, kind) = (who.name.trim(), who.kind.trim());
        let what = if who.thing { "Thing" } else { "Character" };
        let _ = write!(words, "\n{what} \"{name}\": {kind}.");
        for (what, more) in [("Moves", &who.moves), ("Manner", &who.manner)] {
            if !more.trim().is_empty() {
                let _ = write!(words, " {what}: {}", brief(more));
            }
        }
    }
    for place in &library.places {
        let views: Vec<_> = place.views.iter().map(|v| v.name.trim()).collect();
        let (name, looks) = (place.name.trim(), brief(&place.looks));
        let _ = write!(words, "\nPlace \"{name}\": {looks} Views: {views:?}.");
    }
    words
}

fn brief(words: &str) -> String {
    words.trim().chars().take(200).collect()
}

fn text(from: &Value, key: &str) -> String {
    let words = from[key].as_str().unwrap_or_default();
    words.trim().chars().take(1500).collect()
}

/// One of a few words, or the usual one when it is something else.
fn choice<T: DeserializeOwned + Default>(from: &Value, key: &str) -> T {
    let word = text(from, key).to_lowercase().replace([' ', '_'], "-");
    serde_json::from_value(word.into()).unwrap_or_default()
}

fn same(name: &str, wanted: &str) -> bool {
    name.trim().to_lowercase() == wanted.trim().to_lowercase()
}

/// One shot, with names turned into keys. Names that aren't in the library are left out.
fn shot(from: &Value, place: Option<&Place>, library: &Library) -> Option<Shot> {
    let picture = text(from, "picture");
    if picture.is_empty() {
        return None;
    }
    let who = |name: &str| {
        let found = library.characters.iter().find(|c| same(&c.name, name));
        found.map(|c| c.key.clone())
    };
    let mut cast: Vec<String> = Vec::new();
    for name in from["cast"].as_array().into_iter().flatten() {
        if let Some(key) = name.as_str().and_then(who)
            && !cast.contains(&key)
            && cast.len() < MAX_CAST
        {
            cast.push(key);
        }
    }
    let view = text(from, "view");
    let view = place.and_then(|p| p.views.iter().find(|v| same(&v.name, &view)));
    Some(Shot {
        picture,
        motion: text(from, "motion"),
        line: text(from, "line"),
        speaker: who(&text(from, "speaker")),
        close: from["close"].as_bool().unwrap_or_default() && !cast.is_empty(),
        cast,
        view: view.map(|v| v.key.clone()),
        moment: choice(from, "moment"),
        entry: choice(from, "entry"),
        camera: choice(from, "camera"),
        effect: choice(from, "effect"),
        title: text(from, "title").chars().take(MAX_TITLE).collect(),
    })
}

/// Reads the model's answer, which may be wrapped in a code fence or a sentence. An answer with
/// only shots is one scene.
fn parse(answer: &str, shots: u32, library: &Library) -> Option<Storyboard> {
    let json = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
    let whole: Value = serde_json::from_str(json).ok()?;
    let one = std::slice::from_ref(&whole);
    let mut left = shots as usize;
    let mut scenes = Vec::new();
    for from in whole["scenes"].as_array().map_or(one, Vec::as_slice) {
        let name = text(from, "place");
        let place = library.places.iter().find(|p| same(&p.name, &name));
        let shots = from["shots"].as_array().into_iter().flatten();
        let shots = shots.filter_map(|s| shot(s, place, library));
        let shots: Vec<_> = shots.take(left).collect();
        if !shots.is_empty() {
            left -= shots.len();
            scenes.push(Scene {
                place: place.map(|p| p.key.clone()),
                light: text(from, "light"),
                ambience: choice(from, "ambience"),
                shots,
            });
        }
    }
    (!scenes.is_empty()).then(|| Storyboard {
        look: text(&whole, "look"),
        music: text(&whole, "music"),
        scenes,
    })
}

/// Plans `idea` in `shots` shots, with the kept characters and places it names. An answer that
/// can't be read is asked for once more.
pub(crate) async fn plan(
    model: &dyn LanguageModel,
    idea: &str,
    shots: u32,
    library: &Library,
    cancel: CancellationToken,
) -> mbr_svggen::Result<Option<Storyboard>> {
    let mut messages = vec![
        Message::system(system(library)),
        Message::user(format!(
            "Plan exactly {shots} shots for this idea:\n\n{idea}"
        )),
    ];
    let first = model.complete(messages.clone(), cancel.clone()).await?;
    if let Some(board) = parse(&first, shots, library) {
        return Ok(Some(board));
    }
    messages.push(Message::assistant(first));
    messages.push(Message::user(
        "That wasn't the JSON object described. Answer again with only that object.",
    ));
    let second = model.complete(messages, cancel).await?;
    Ok(parse(&second, shots, library))
}

#[cfg(test)]
mod tests {
    use mbr_storyboard::{Ambience, Camera, Character, Effect, Entry, Moment, View};
    use serde_json::json;

    use super::*;

    fn library() -> Library {
        Library {
            characters: vec![Character {
                key: "c1".into(),
                name: "Ember".into(),
                kind: "kobold".into(),
                ..Character::default()
            }],
            places: vec![Place {
                key: "p1".into(),
                name: "The burrow".into(),
                views: vec![View {
                    key: "v1".into(),
                    name: "Hearth".into(),
                    ..View::default()
                }],
                ..Place::default()
            }],
        }
    }

    #[test]
    fn an_answer_with_only_shots_is_one_scene() {
        let answer = "Here you go:\n```json\n{\"title\":\"x\",\"look\":\" ink \",\"shots\":[\
            {\"picture\":\" a door \",\"motion\":\"it opens\",\"line\":\" Knock. \"},{\"picture\":\" \",\"motion\":\"\"},\
            {\"picture\":\"b\",\"motion\":\"\"},{\"picture\":\"c\",\"motion\":\"\"}]}\n```";
        let board = parse(answer, 2, &Library::default()).unwrap();
        assert_eq!((board.look.as_str(), board.music.as_str()), ("ink", ""));
        assert_eq!(board.scenes.len(), 1);
        let shots = &board.scenes[0].shots;
        assert_eq!(shots.len(), 2);
        assert_eq!(shots[0].picture, "a door");
        assert_eq!(shots[0].line, "Knock.");
        assert_eq!(shots[1].line, "");
    }

    #[test]
    fn names_become_keys_and_strangers_are_left_out() {
        let answer = json!({ "look": "ink", "scenes": [
            { "place": "the burrow", "light": "dusk", "ambience": "Fire", "shots": [{
                "picture": "Ember by the fire", "cast": ["ember", "Ember", "Bob"], "view": "hearth",
                "speaker": "EMBER", "close": true, "moment": "Hit", "entry": "black", "camera": "Push in", "effect": "bang", "title": "EMBER",
            }] },
            { "place": "a forest", "shots": [
                { "picture": "trees", "cast": "Ember", "view": "hearth", "close": true, "moment": 3 },
                { "picture": "one too many" },
            ] },
        ] });
        let board = parse(&answer.to_string(), 2, &library()).unwrap();
        let first = &board.scenes[0];
        assert_eq!(first.place.as_deref(), Some("p1"));
        let shot = &first.shots[0];
        assert_eq!(shot.cast, ["c1"]);
        assert_eq!(
            (shot.view.as_deref(), shot.speaker.as_deref()),
            (Some("v1"), Some("c1"))
        );
        assert_eq!((shot.moment, shot.entry), (Moment::Hit, Entry::Black));
        assert!(shot.close);
        let sounds = (first.ambience, shot.camera, shot.effect);
        assert_eq!(sounds, (Ambience::Fire, Camera::PushIn, Effect::None));
        let second = &board.scenes[1];
        assert_eq!((second.place.as_deref(), second.shots.len()), (None, 1));
        let shot = &second.shots[0];
        assert_eq!((shot.view.as_deref(), shot.close), (None, false));
    }

    #[test]
    fn the_model_hears_about_whats_kept() {
        let words = system(&library());
        assert!(words.contains("Character \"Ember\": kobold."), "{words}");
        assert!(words.contains("Views: [\"Hearth\"]"), "{words}");
        assert!(system(&Library::default()).ends_with(NO_LIBRARY));
    }

    #[test]
    fn an_answer_without_shots_is_refused() {
        for answer in ["", "}{", "{\"look\":\"x\",\"shots\":[]}", "no"] {
            assert_eq!(parse(answer, 3, &Library::default()), None, "{answer}");
        }
    }
}
