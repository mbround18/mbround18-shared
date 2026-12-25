use serde::{Deserialize, Serialize};

/// Most views of one place.
pub const MAX_VIEWS: usize = 12;

/// Someone who appears in more than one shot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Character {
    /// What shots call them by; unique among the characters.
    pub key: String,
    /// Their name in shots and lines.
    pub name: String,
    /// What they are in a few words, such as "small orange kobold with a blue scarf". A painter
    /// has never heard of the name, so this takes its place.
    pub kind: String,
    /// Everything else to see: build, colours, clothes, marks.
    pub looks: String,
    /// How they move, such as "quick hops, tail always swishing".
    pub moves: String,
    /// How they carry themselves, such as "curious, brave, easily startled".
    pub manner: String,
    /// The preset voice that says their lines, whatever the caller's narrator calls it.
    pub voice: String,
    /// How they sound: age, pitch, texture, pace, accent. A voice is made from it; see
    /// [`Character::voice_prompt`].
    pub sounds: String,
    /// The voice that was made for them, once there is one. It says their lines instead of
    /// `voice`.
    pub voice_profile: Option<String>,
    /// The reference sheet, once there is one.
    pub sheet: Option<String>,
    /// A picture of the face alone, once there is one. Close-ups are made from it, and other
    /// shots from it and the sheet while there is room for both: on a sheet the face is too small
    /// to keep its marks and which side they are on.
    pub face: Option<String>,
    /// Whether this is a thing, such as a van or a sword, instead of someone.
    pub thing: bool,
}

/// Somewhere a film can come back to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    /// What scenes call it by; unique among the places.
    pub key: String,
    /// Its name in shots and lines.
    pub name: String,
    /// What every view of it shares: materials, colours, furniture, what grows there.
    pub looks: String,
    /// The first is the usual one. At most [`MAX_VIEWS`].
    pub views: Vec<View>,
}

/// One camera position in a [`Place`]. The camera of a reference picture can't be turned, so
/// each side of a room that a film shows is a view of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct View {
    /// What shots call it by; unique in its place.
    pub key: String,
    /// Such as "the fireplace" or "outside".
    pub name: String,
    /// What this side of the place shows.
    pub words: String,
    /// The picture, once there is one.
    pub picture: Option<String>,
}

/// Everyone and everywhere a storyboard can name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    /// In any order.
    pub characters: Vec<Character>,
    /// In any order.
    pub places: Vec<Place>,
}

/// What an [`Error`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// A [`Character`].
    Character,
    /// A [`Place`].
    Place,
    /// A [`View`].
    View,
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Character => "character",
            Self::Place => "place",
            Self::View => "view",
        })
    }
}

/// Why a shot can't be painted, or something can't be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The library has nothing by that key.
    #[error("there is no {kind} “{key}”")]
    Unknown {
        /// What was looked for.
        kind: Kind,
        /// The key looked for.
        key: String,
    },
    /// It has no picture yet.
    #[error("the {kind} “{name}” has no picture yet")]
    Undrawn {
        /// What it is.
        kind: Kind,
        /// Its name.
        name: String,
    },
    /// More characters than a painter can keep apart.
    #[error("{0} characters are in one shot, and at most {max} can be", max = crate::MAX_CAST)]
    Crowded(usize),
    /// More than [`MAX_VIEWS`].
    #[error("{0} views of one place, and at most {MAX_VIEWS} are kept")]
    TooManyViews(usize),
    /// A field that can't be empty.
    #[error("the {kind} needs its {field}")]
    Blank {
        /// What it is.
        kind: Kind,
        /// The empty field.
        field: &'static str,
    },
}

fn filled(kind: Kind, fields: &[(&'static str, &str)]) -> Result<(), Error> {
    match fields.iter().find(|(_, value)| value.trim().is_empty()) {
        Some((field, _)) => Err(Error::Blank { kind, field }),
        None => Ok(()),
    }
}

impl Character {
    /// Whether there is enough here to draw them.
    ///
    /// # Errors
    /// [`Error::Blank`] without a name or a kind.
    pub fn check(&self) -> Result<(), Error> {
        filled(
            Kind::Character,
            &[("name", &self.name), ("kind", &self.kind)],
        )
    }
}

impl Place {
    /// Whether there is enough here to draw it.
    ///
    /// # Errors
    /// [`Error::Blank`] without a name or looks, or with a view that has no name;
    /// [`Error::TooManyViews`].
    pub fn check(&self) -> Result<(), Error> {
        filled(Kind::Place, &[("name", &self.name), ("looks", &self.looks)])?;
        if self.views.len() > MAX_VIEWS {
            return Err(Error::TooManyViews(self.views.len()));
        }
        self.views
            .iter()
            .try_for_each(|view| filled(Kind::View, &[("name", &view.name)]))
    }

    /// The view by its key, or the first.
    ///
    /// # Errors
    /// [`Error::Unknown`] if there is no such view, or none at all.
    pub fn view(&self, key: Option<&str>) -> Result<&View, Error> {
        self.views
            .iter()
            .find(|view| key.is_none_or(|key| view.key == key))
            .ok_or_else(|| Error::Unknown {
                kind: Kind::View,
                key: key.unwrap_or(&self.name).to_owned(),
            })
    }
}

impl Library {
    /// The character by their key.
    ///
    /// # Errors
    /// [`Error::Unknown`].
    pub fn character(&self, key: &str) -> Result<&Character, Error> {
        let found = self.characters.iter().find(|c| c.key == key);
        found.ok_or_else(|| Error::Unknown {
            kind: Kind::Character,
            key: key.to_owned(),
        })
    }

    /// The place by its key.
    ///
    /// # Errors
    /// [`Error::Unknown`].
    pub fn place(&self, key: &str) -> Result<&Place, Error> {
        let found = self.places.iter().find(|p| p.key == key);
        found.ok_or_else(|| Error::Unknown {
            kind: Kind::Place,
            key: key.to_owned(),
        })
    }
}
