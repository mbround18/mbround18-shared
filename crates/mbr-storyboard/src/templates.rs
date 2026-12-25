use crate::{Ambience, Camera, Character, Entry, Moment, Scene, Shot, Storyboard};

/// A character intro of four shots, about 15 seconds: out of the dark, what they are like, one
/// big hit with their name on it, and a last look. A start to edit, not a finished film.
///
/// `place` is the key of a [`Place`](crate::Place) to set it in.
#[must_use]
pub fn intro(who: &Character, place: Option<&str>, look: &str) -> Storyboard {
    let name = who.name.trim();
    let shot = |picture: String, motion: String, line: String| Shot {
        picture,
        motion,
        line,
        cast: vec![who.key.clone()],
        ..Shot::default()
    };
    let manner = who.manner.trim().trim_end_matches('.');
    Storyboard {
        look: look.to_owned(),
        music: "heroic orchestral trailer, low drums building to brass, bold and playful".into(),
        scenes: vec![Scene {
            place: place.map(Into::into),
            light: "dim, with one warm shaft of light".into(),
            ambience: Ambience::None,
            shots: vec![
                Shot {
                    entry: Entry::Black,
                    camera: Camera::PushIn,
                    ..shot(
                        format!("Wide shot. {name} stands small in the middle, facing the camera."),
                        format!("{name} slowly looks up. The camera stays still."),
                        "Some heroes are born to greatness.".into(),
                    )
                },
                shot(
                    format!("Medium shot. {name} in the middle of a quick, lively movement."),
                    format!("{name} moves about in their usual way. The camera stays still."),
                    if manner.is_empty() {
                        "This one had other plans.".into()
                    } else {
                        format!("This one is {manner}.")
                    },
                ),
                Shot {
                    moment: Moment::Hit,
                    title: name.to_owned(),
                    ..shot(
                        format!(
                            "Dramatic low angle. {name} leaps towards the camera, sparks and \
                             golden light behind."
                        ),
                        format!("{name} hangs in the air as sparks fly past."),
                        String::new(),
                    )
                },
                Shot {
                    close: true,
                    entry: Entry::Dissolve,
                    camera: Camera::PushIn,
                    ..shot(
                        format!("{name} looks straight at the camera with a sly smile."),
                        format!("{name} blinks and smiles. The camera stays still."),
                        format!("Remember the name. {name}."),
                    )
                },
            ],
        }],
    }
}
