//! The words. Their shape comes from tests with FLUX.2 \[klein\], which edits what it is shown:
//! it holds on to a face or a room, and to the camera angle as well.

use crate::{Character, Error, Kind, Library, Place, Scene, Shot, View};

/// Most characters in one shot; with a place that makes four references.
pub const MAX_CAST: usize = 3;
/// Most pictures a painter is shown at once; with more it starts to mix them up.
const MAX_REFERENCES: usize = 4;

/// One picture to paint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Painting {
    /// Calls the references "image 1", "image 2" and so on.
    pub prompt: String,
    /// The pictures, in that order.
    pub references: Vec<String>,
}

/// A name in the text, and what a model that has never heard it reads instead.
struct Stand<'a> {
    name: &'a str,
    /// Without an article.
    kind: &'a str,
    /// Which reference, when there are any.
    image: Option<usize>,
    /// Which reference has their face up close, when that is another one.
    face: Option<usize>,
}

/// `words` as sentences to put before others: trimmed, and closed.
fn sentence(words: &str) -> String {
    let words = words.trim();
    match words.chars().last() {
        None => String::new(),
        Some('.' | '!' | '?' | '…') => words.to_owned(),
        Some(_) => format!("{words}."),
    }
}

fn paragraph(parts: &[String]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(String::as_str)
        .filter(|part| !part.is_empty())
        .collect();
    parts.join(" ")
}

/// Puts what everyone is in place of their names. The first mention says which picture they are
/// in; whoever isn't mentioned is added at the end.
fn cast(words: &str, stands: &[Stand<'_>]) -> String {
    let mut order: Vec<usize> = (0..stands.len()).collect();
    // "Pip the Elder" before "Pip".
    order.sort_by_key(|&i| std::cmp::Reverse(stands[i].name.trim().len()));
    let mut told = vec![false; stands.len()];
    let mut out = String::with_capacity(words.len() * 2);
    let mut rest = words;
    while let Some(next) = rest.chars().next() {
        let starts_word = !out.chars().next_back().is_some_and(char::is_alphanumeric);
        let named = order.iter().copied().find(|&i| {
            let name = stands[i].name.trim();
            starts_word
                && !name.is_empty()
                && rest
                    .strip_prefix(name)
                    .is_some_and(|after| !after.chars().next().is_some_and(char::is_alphanumeric))
        });
        let Some(i) = named else {
            out.push(next);
            rest = &rest[next.len_utf8()..];
            continue;
        };
        rest = &rest[stands[i].name.trim().len()..];
        let opens = out
            .trim_end()
            .chars()
            .next_back()
            .is_none_or(|c| ".!?…".contains(c));
        out.push_str(if opens { "The " } else { "the " });
        out.push_str(stands[i].kind.trim());
        let owns = rest.starts_with("'s") || rest.starts_with("’s");
        if let Some(image) = stands[i].image
            && !told[i]
            && !owns
        {
            out.push_str(" from image ");
            out.push_str(&image.to_string());
            if let Some(face) = stands[i].face {
                out.push_str(", with the face from image ");
                out.push_str(&face.to_string());
                if rest.starts_with(' ') {
                    out.push(',');
                }
            }
            told[i] = true;
        } else if stands[i].image.is_none() {
            told[i] = true;
        }
    }
    let mut out = vec![sentence(&out)];
    for (stand, _) in stands.iter().zip(&told).filter(|(_, told)| !**told) {
        let kind = stand.kind.trim();
        out.push(stand.image.map_or_else(
            || format!("The {kind} is there."),
            |image| {
                let face = stand.face.map_or_else(String::new, |face| {
                    format!(", with the face from image {face}")
                });
                format!("The {kind} is the one from image {image}{face}.")
            },
        ));
    }
    paragraph(&out)
}

impl Library {
    /// Everyone in the shot, each once.
    fn everyone(&self, shot: &Shot) -> Result<Vec<&Character>, Error> {
        let mut keys: Vec<&str> = Vec::new();
        for key in &shot.cast {
            if !keys.contains(&key.as_str()) {
                keys.push(key);
            }
        }
        if keys.len() > MAX_CAST {
            return Err(Error::Crowded(keys.len()));
        }
        keys.into_iter().map(|key| self.character(key)).collect()
    }

    /// The shot's first frame: a prompt, and the pictures it counts on.
    ///
    /// # Errors
    /// [`Error::Unknown`] or [`Error::Undrawn`] naming who or what is missing, and
    /// [`Error::Crowded`].
    pub fn painting(&self, look: &str, scene: &Scene, shot: &Shot) -> Result<Painting, Error> {
        let mut references = Vec::new();
        let mut stands = Vec::new();
        let everyone = self.everyone(shot)?;
        // On a sheet the face is small, so an eye or a scar is lost unless it is shown as well.
        let mut spare =
            MAX_REFERENCES.saturating_sub(everyone.len() + usize::from(scene.place.is_some()));
        for who in everyone {
            let face = who.face.as_ref().filter(|_| shot.close);
            references.push(face.or(who.sheet.as_ref()).cloned().ok_or_else(|| {
                Error::Undrawn {
                    kind: Kind::Character,
                    name: who.name.clone(),
                }
            })?);
            let image = references.len();
            let also = who
                .face
                .as_ref()
                .filter(|_| spare > 0 && !shot.close && !who.thing);
            if let Some(face) = also {
                references.push(face.clone());
                spare -= 1;
            }
            stands.push(Stand {
                name: &who.name,
                kind: &who.kind,
                image: Some(image),
                face: also.map(|_| image + 1),
            });
        }
        let mut parts = vec![cast(&shot.picture, &stands)];
        if shot.close {
            parts.insert(0, "Close-up.".into());
        }
        if let Some(key) = &scene.place {
            let place = self.place(key)?;
            let view = place.view(shot.view.as_deref())?;
            references.push(view.picture.clone().ok_or_else(|| Error::Undrawn {
                kind: Kind::View,
                name: format!("{}, {}", place.name, view.name),
            })?);
            let image = references.len();
            parts.push(if shot.close {
                format!("Behind, out of focus, is the place from image {image}.")
            } else {
                format!(
                    "It happens in the place from image {image}. Keep that place exactly the \
                     same: the same things in the same positions."
                )
            });
        }
        if !scene.light.trim().is_empty() {
            parts.push(format!("The light: {}", sentence(&scene.light)));
        }
        parts.push(sentence(look));
        if let ([only], Some(_), false) = (stands.as_slice(), &scene.place, shot.close) {
            // Otherwise the painter often puts them there twice, one in each chair.
            parts.push(format!(
                "There is exactly one {} in the picture; the rest of the place is empty.",
                only.kind.trim()
            ));
        }
        Ok(Painting {
            prompt: paragraph(&parts),
            references,
        })
    }

    /// The shot's movement, for an animator that starts from the painted picture: what happens,
    /// then how whoever is in it moves and carries themselves.
    ///
    /// # Errors
    /// [`Error::Unknown`] and [`Error::Crowded`].
    pub fn clip(&self, shot: &Shot) -> Result<String, Error> {
        let everyone = self.everyone(shot)?;
        let stands: Vec<Stand<'_>> = everyone
            .iter()
            .map(|who| Stand {
                name: &who.name,
                kind: &who.kind,
                image: None,
                face: None,
            })
            .collect();
        let mut parts = vec![cast(&shot.motion, &stands)];
        for who in everyone {
            let ways: Vec<&str> = [who.moves.trim(), who.manner.trim()]
                .into_iter()
                .filter(|way| !way.is_empty())
                .collect();
            if !ways.is_empty() {
                parts.push(sentence(&format!(
                    "The {}: {}",
                    who.kind.trim(),
                    ways.join("; ")
                )));
            }
        }
        Ok(paragraph(&parts))
    }
}

/// Said of every picture that others will be made from: they would inherit a border.
const WHOLE: &str = "The picture fills the whole frame, no border, no signature, no text.";

impl Character {
    /// The picture that every shot of them is made from. `from_picture` when the painter is also
    /// given a picture of them as image 1.
    #[must_use]
    pub fn sheet_prompt(&self, look: &str, from_picture: bool) -> String {
        let who = if from_picture {
            format!("the {} from image 1", self.kind.trim())
        } else {
            format!("one {}", self.kind.trim())
        };
        let (sheet, same) = if self.thing {
            (
                format!(
                    "Reference sheet of {who}: front view, side view and back view, side by side \
                     on a plain pale background. Nobody is there."
                ),
                "The same shape, colours, markings and wear in all three views.",
            )
        } else {
            (
                format!(
                    "Character reference sheet of {who}: full body standing front view, side \
                     view and back view, side by side on a plain pale background."
                ),
                "The same face, build, colours and clothes in all three views.",
            )
        };
        paragraph(&[
            sheet,
            sentence(&self.looks),
            same.into(),
            sentence(look),
            WHOLE.into(),
        ])
    }

    /// The picture that close-ups are made from. `from_picture` when the painter is also given
    /// the sheet, or another picture of them, as image 1.
    #[must_use]
    pub fn face_prompt(&self, look: &str, from_picture: bool) -> String {
        let kind = self.kind.trim();
        let who = if from_picture {
            format!("the {kind} from image 1")
        } else {
            format!("one {kind}")
        };
        let framing = if self.thing {
            "Close view of"
        } else {
            "Portrait of"
        };
        let pose = if self.thing {
            "front view"
        } else {
            "head and shoulders, front view, looking straight into the camera, calm"
        };
        paragraph(&[
            format!("{framing} {who}, {pose}, on a plain grey background, in even light."),
            sentence(&self.looks),
            sentence(look),
            WHOLE.into(),
        ])
    }

    /// What a voice designer is told: how they sound, or a suggestion from what they are, how
    /// they look and how they behave when that is blank.
    #[must_use]
    pub fn voice_prompt(&self) -> String {
        if !self.sounds.trim().is_empty() {
            return sentence(&self.sounds);
        }
        paragraph(&[
            sentence(&format!("The voice of this {}", self.kind.trim())),
            sentence(&self.looks),
            sentence(&self.manner),
            "Their build, age and temper can be heard in it.".into(),
        ])
    }
}

impl Place {
    /// One view of it, empty, painted from words alone: with another view as a reference the
    /// painter would keep its camera angle.
    #[must_use]
    pub fn view_prompt(&self, view: &View, look: &str) -> String {
        paragraph(&[
            sentence(&view.words),
            sentence(&self.looks),
            "Nobody is there.".into(),
            sentence(look),
            WHOLE.into(),
        ])
    }
}
