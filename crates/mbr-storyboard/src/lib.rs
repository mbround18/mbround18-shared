//! Characters and places that stay the same from shot to shot.
//!
//! A [`Library`] keeps each [`Character`] (looks, movement, manner, voice) and [`Place`] with a
//! picture of it. A [`Shot`] in a [`Scene`] names who and where, and [`Library::painting`] turns
//! that into a prompt and the reference pictures it counts on, for any painter that takes
//! numbered references. [`Library::clip`] does the same for the animator.
//!
//! Nothing here paints, stores or sends anything. Pictures are opaque strings: a file name, a
//! URL or an id, whatever the caller can find them by.
#![forbid(unsafe_code)]

mod library;
mod prompts;
mod templates;

pub use library::{Character, Error, Kind, Library, MAX_VIEWS, Place, View};
pub use prompts::{MAX_CAST, Painting};
pub use templates::intro;

use serde::{Deserialize, Serialize};

/// A film on paper.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Storyboard {
    /// The art style, colours and mood of every picture.
    pub look: String,
    /// The music: instruments, tempo and mood.
    pub music: String,
    /// In order.
    pub scenes: Vec<Scene>,
}

/// Shots that happen in one place, in one light.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scene {
    /// The key of a [`Place`]; without one, the shots describe where they are.
    pub place: Option<String>,
    /// The time of day, the light and the weather, such as "late at night, only the fire glows".
    pub light: String,
    /// What is heard all through it.
    pub ambience: Ambience,
    /// In order.
    pub shots: Vec<Shot>,
}

/// One picture that moves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shot {
    /// The first frame, in words. Characters can be called by name.
    pub picture: String,
    /// What moves, and what the camera does.
    pub motion: String,
    /// What is said over it.
    pub line: String,
    /// The key of the [`Character`] who says the line; without one, the narrator does.
    pub speaker: Option<String>,
    /// The keys of everyone in the picture, at most [`MAX_CAST`].
    pub cast: Vec<String>,
    /// The key of the place's [`View`]; without one, its first.
    pub view: Option<String>,
    /// A face fills the frame and the place is a blur behind it.
    pub close: bool,
    /// What the film does to it.
    pub moment: Moment,
    /// How it takes over from the shot before.
    pub entry: Entry,
    /// What the camera does. The film adds this to the finished clip, because animators mostly
    /// ignore camera directions.
    pub camera: Camera,
    /// One sound as it starts.
    pub effect: Effect,
    /// Words over the picture.
    pub title: String,
}

/// What the film does to a shot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Moment {
    /// Nothing.
    #[default]
    None,
    /// A flash, a shake and a boom.
    Hit,
    /// Slow motion.
    Slow,
}

/// How a shot takes over from the one before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    /// At once.
    #[default]
    Cut,
    /// Out of the last frame of the shot before.
    Dissolve,
    /// Through black.
    Black,
    /// The camera whips round to it.
    Whip,
}

/// What the camera does during a shot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Camera {
    /// Nothing.
    #[default]
    Still,
    /// Closer.
    PushIn,
    /// Further away.
    PullOut,
    /// Across, from right to left.
    PanLeft,
    /// Across, from left to right.
    PanRight,
    /// From the bottom to the top.
    TiltUp,
    /// From the top to the bottom.
    TiltDown,
}

/// What is heard all through a scene, quietly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ambience {
    /// Nothing.
    #[default]
    None,
    /// Steady rain.
    Rain,
    /// Gusts of wind.
    Wind,
    /// A crackling fire.
    Fire,
    /// An engine idling.
    Engine,
    /// The hum of neon and machines.
    Hum,
}

/// A sound at the start of a shot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    /// Nothing.
    #[default]
    None,
    /// A switch or a latch.
    Click,
    /// Something quick going past.
    Whoosh,
    /// An engine revving up.
    Engine,
    /// Two electronic beeps.
    Beep,
    /// Thunder.
    Thunder,
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[doc = include_str!("../llms.md")]
struct ReadmeDoctests;
