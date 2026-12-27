//! What a pipeline is, and the checks made before any model is loaded.

use std::collections::HashMap;
use std::fmt;
use std::hash::BuildHasher;

use mbr_audiogen::{MAX_SAMPLE_CHARS, SECONDS_RANGE, VoiceRequest};
use mbr_storyboard::{Ambience, Camera, Effect, Entry, Moment};
use mbr_videogen::VideoTier;
use serde::{Deserialize, Serialize};

use crate::board::MAX_SHOTS;
use crate::library::{Pick, Set};
use crate::sounds;

/// Most steps in one pipeline: a picture, a clip and a line for each of 160 shots, which is over
/// ten minutes, and some over.
pub const MAX_STEPS: usize = 640;
/// Longest prompt or card text, in characters.
pub const MAX_CHARS: usize = 4000;
/// Longest title over a clip, in characters.
pub(crate) const MAX_TITLE: usize = 80;
/// Longest clip, in seconds; a looping clip loses one of them to its cross-fade.
pub const MAX_SECONDS: u32 = 5;

/// Steps, run in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pipeline {
    /// The steps.
    pub steps: Vec<Step>,
}

/// One step and the name later steps refer to it by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Lowercase letters, digits and `-`; also the name of the step's files.
    pub id: String,
    /// What it makes.
    #[serde(flatten)]
    pub kind: StepKind,
}

/// What a step makes. Every description may quote an earlier step's words with `{{id}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum StepKind {
    /// Words from the language model.
    Text {
        /// What to write.
        prompt: String,
    },
    /// The person's own words, for several steps to share.
    Note {
        /// The words. Not `text`, which is where a step's result goes.
        words: String,
    },
    /// A storyboard planned by the language model, as JSON.
    Board {
        /// What the film is about.
        idea: String,
        /// How many shots.
        shots: u32,
    },
    /// A picture.
    Image {
        /// What to paint.
        prompt: String,
        /// Pixels; a multiple of 16.
        width: u32,
        /// Pixels; a multiple of 16.
        height: u32,
        /// `None` draws one.
        seed: Option<u64>,
        /// Who and where, from the library.
        #[serde(flatten)]
        set: Set,
    },
    /// A vector picture.
    Svg {
        /// How it is made.
        route: SvgRoute,
        /// What to draw; unused when tracing an earlier picture.
        #[serde(default)]
        prompt: String,
        /// The step whose picture to trace.
        from: Option<String>,
        /// Most colours in a trace.
        palette: u16,
    },
    /// A short clip.
    Video {
        /// What happens.
        prompt: String,
        /// The step whose picture, or whose clip's last frame, is the first frame.
        from: Option<String>,
        /// Length.
        seconds: u32,
        /// Whether the end runs into the start.
        looping: bool,
        /// `draft`, `preview` or `final`.
        tier: Tier,
        /// `None` draws one.
        seed: Option<u64>,
        /// Whose way of moving to add.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cast: Vec<Pick>,
    },
    /// Clips cut together in order, with sound if there is any.
    Film {
        /// The clip steps.
        clips: Vec<String>,
        /// The step whose music or recording plays under it.
        #[serde(default)]
        music: Option<String>,
        /// What is said, and over which clips.
        #[serde(default)]
        lines: Vec<Spoken>,
        /// The clips that don't just play after a plain cut.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cuts: Vec<Edit>,
    },
    /// A recording of the person's own.
    Sound {
        /// The name the server gave the upload.
        file: String,
        /// What the person called it.
        #[serde(default)]
        name: String,
    },
    /// Instrumental music.
    Music {
        /// Mood, instruments, tempo.
        prompt: String,
        /// Length.
        seconds: u32,
        /// `None` draws one.
        seed: Option<u64>,
    },
    /// A line read aloud.
    Voice {
        /// What to say. Not `text`, which is what a step wrote.
        line: String,
        /// Who says it; `None` is the narrator's usual voice.
        voice: Option<String>,
        /// The character who says it, in their own voice if they have one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speaker: Option<Pick>,
    },
    /// Three voices made up from a description, to choose one from.
    Voices {
        /// How it sounds.
        description: String,
        /// What each of them says.
        line: String,
    },
    /// A printable card (PDF).
    Card {
        /// The heading.
        title: String,
        /// The text; blank lines separate paragraphs.
        body: String,
        /// The step whose picture goes on it.
        from: Option<String>,
    },
}

/// A line said over a clip of a film.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spoken {
    /// The clip step.
    pub clip: String,
    /// The voice step, or a recording of the line.
    pub voice: String,
}

/// What a film does to one of its clips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// The clip step.
    pub clip: String,
    /// A blow, or slow motion.
    #[serde(default)]
    pub moment: Moment,
    /// How it takes over from the clip before.
    #[serde(default)]
    pub entry: Entry,
    /// Words over it.
    #[serde(default)]
    pub title: String,
    /// How the camera moves over it.
    #[serde(default)]
    pub camera: Camera,
    /// What is heard as it starts.
    #[serde(default)]
    pub effect: Effect,
    /// What is heard all through it.
    #[serde(default)]
    pub ambience: Ambience,
}

/// How a vector picture is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SvgRoute {
    /// Trace a painted picture into shapes.
    Trace,
    /// The language model writes the document and improves it.
    Draw,
}

/// A clip's quality tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// The small model.
    Draft,
    /// The large model, few steps.
    Preview,
    /// The large model.
    Final,
}

impl From<Tier> for VideoTier {
    fn from(tier: Tier) -> Self {
        match tier {
            Tier::Draft => Self::Draft,
            Tier::Preview => Self::Preview,
            Tier::Final => Self::Final,
        }
    }
}

impl StepKind {
    /// The kind's name, as in the JSON.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::Note { .. } => "note",
            Self::Board { .. } => "board",
            Self::Film { .. } => "film",
            Self::Image { .. } => "image",
            Self::Svg { .. } => "svg",
            Self::Video { .. } => "video",
            Self::Card { .. } => "card",
            Self::Sound { .. } => "sound",
            Self::Music { .. } => "music",
            Self::Voice { .. } => "voice",
            Self::Voices { .. } => "voices",
        }
    }

    const fn makes_picture(&self) -> bool {
        matches!(self, Self::Image { .. } | Self::Svg { .. })
    }

    const fn makes_words(&self) -> bool {
        matches!(self, Self::Text { .. } | Self::Note { .. })
    }

    /// The ids of every step this one uses.
    pub(crate) fn uses(&self) -> Vec<&str> {
        let mut ids: Vec<_> = self.source().into_iter().collect();
        if let Self::Film {
            clips,
            music,
            lines,
            ..
        } = self
        {
            let lines = lines.iter().map(|l| &l.voice);
            ids.extend(clips.iter().chain(music).chain(lines).map(String::as_str));
        }
        for template in self.templates() {
            ids.extend(pieces(template).into_iter().filter_map(|p| match p {
                Piece::Quote(id) => Some(id),
                Piece::Text(_) => None,
            }));
        }
        ids
    }

    fn templates(&self) -> Vec<&str> {
        match self {
            Self::Note { .. } | Self::Film { .. } | Self::Sound { .. } | Self::Voices { .. } => {
                Vec::new()
            }
            Self::Board { idea, .. } => vec![idea],
            Self::Text { prompt }
            | Self::Image { prompt, .. }
            | Self::Svg { prompt, .. }
            | Self::Video { prompt, .. }
            | Self::Music { prompt, .. } => vec![prompt],
            Self::Voice { line, .. } => vec![line],
            Self::Card { title, body, .. } => vec![title, body],
        }
    }

    fn source(&self) -> Option<&str> {
        match self {
            Self::Svg { from, .. } | Self::Video { from, .. } | Self::Card { from, .. } => {
                from.as_deref()
            }
            Self::Text { .. }
            | Self::Note { .. }
            | Self::Board { .. }
            | Self::Film { .. }
            | Self::Image { .. }
            | Self::Sound { .. }
            | Self::Music { .. }
            | Self::Voice { .. }
            | Self::Voices { .. } => None,
        }
    }
}

/// Why a pipeline can't run, and which step is at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The step's id; `None` when it is the pipeline as a whole.
    pub step: Option<String>,
    /// What is wrong, for the person who wrote it.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.step {
            Some(step) => write!(f, "Step “{step}”: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for Problem {}

/// The pieces of a template: literal text, and the ids inside `{{…}}`.
fn pieces(template: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((id, tail)) = after.split_once("}}") else {
            break;
        };
        out.push(Piece::Text(before));
        out.push(Piece::Quote(id.trim()));
        rest = tail;
    }
    out.push(Piece::Text(rest));
    out
}

enum Piece<'a> {
    Text(&'a str),
    Quote(&'a str),
}

/// `template` with each `{{id}}` replaced by that step's words. The inserted words are not
/// expanded again.
#[must_use]
pub fn expand<S: BuildHasher>(template: &str, words: &HashMap<String, String, S>) -> String {
    pieces(template)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Quote(id) => words.get(id).map_or("", |w| w.trim()),
        })
        .collect()
}

impl Pipeline {
    /// Checks everything that can be known before a model runs.
    ///
    /// # Errors
    /// The first [`Problem`], in step order.
    pub fn validate(&self) -> Result<(), Problem> {
        let whole = |message: String| Problem {
            step: None,
            message,
        };
        if self.steps.is_empty() {
            return Err(whole("Add a step first.".into()));
        }
        if self.steps.len() > MAX_STEPS {
            return Err(whole(format!("At most {MAX_STEPS} steps.")));
        }
        for (i, step) in self.steps.iter().enumerate() {
            let earlier = &self.steps[..i];
            step.validate(earlier).map_err(|message| Problem {
                step: Some(step.id.chars().take(40).collect()),
                message,
            })?;
        }
        Ok(())
    }
}

impl Step {
    fn validate(&self, earlier: &[Self]) -> Result<(), String> {
        let id_ok = (1..=32).contains(&self.id.len())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !id_ok {
            return Err("names use 1 to 32 lowercase letters, digits and dashes.".into());
        }
        let find = |id: &str| earlier.iter().find(|s| s.id == id);
        if find(&self.id).is_some() {
            return Err("another step has this name.".into());
        }
        for template in self.kind.templates() {
            if template.chars().count() > MAX_CHARS {
                return Err(format!("keep it under {MAX_CHARS} characters."));
            }
            for piece in pieces(template) {
                let Piece::Quote(id) = piece else { continue };
                match find(id) {
                    Some(s) if s.kind.makes_words() => {}
                    Some(_) => return Err(format!("“{id}” doesn't write text to quote.")),
                    None => return Err(format!("there is no earlier step called “{id}”.")),
                }
            }
        }
        if let Some(id) = self.kind.source() {
            match find(id) {
                Some(s) if s.kind.makes_picture() => {}
                Some(Self {
                    kind: StepKind::Video { .. },
                    ..
                }) if matches!(self.kind, StepKind::Video { .. }) => {}
                Some(_) => return Err(format!("“{id}” doesn't make a picture.")),
                None => return Err(format!("there is no earlier step called “{id}”.")),
            }
        }
        if let StepKind::Film {
            clips,
            music,
            lines,
            cuts,
        } = &self.kind
        {
            check_film(clips, music.as_deref(), lines, |id| {
                find(id).map(|s| &s.kind)
            })?;
            check_cuts(clips, cuts)?;
        }
        self.kind.validate_options()
    }
}

fn check_film<'a>(
    clips: &[String],
    music: Option<&str>,
    lines: &[Spoken],
    find: impl Fn(&str) -> Option<&'a StepKind>,
) -> Result<(), String> {
    for id in clips {
        if !matches!(find(id), Some(StepKind::Video { .. })) {
            return Err(format!("there is no earlier clip called “{id}”."));
        }
    }
    if let Some(id) = music
        && !matches!(
            find(id),
            Some(StepKind::Music { .. } | StepKind::Sound { .. })
        )
    {
        return Err(format!("there is no earlier music called “{id}”."));
    }
    for (i, Spoken { clip, voice }) in lines.iter().enumerate() {
        if !clips.contains(clip) {
            return Err(format!("“{clip}” has a line but isn't in the film."));
        }
        if lines[..i].iter().any(|l| l.clip == *clip) {
            return Err(format!("“{clip}” can only have one line."));
        }
        if !matches!(
            find(voice),
            Some(StepKind::Voice { .. } | StepKind::Sound { .. })
        ) {
            return Err(format!("there is no earlier line called “{voice}”."));
        }
    }
    Ok(())
}

fn check_cuts(clips: &[String], cuts: &[Edit]) -> Result<(), String> {
    for (i, cut) in cuts.iter().enumerate() {
        if !clips.contains(&cut.clip) || cuts[..i].iter().any(|c| c.clip == cut.clip) {
            return Err(format!("“{}” is cut twice or isn't in the film.", cut.clip));
        }
        if cut.title.chars().count() > MAX_TITLE {
            return Err(format!("keep titles under {MAX_TITLE} characters."));
        }
    }
    Ok(())
}

impl StepKind {
    fn validate_options(&self) -> Result<(), String> {
        let blank = |s: &str| s.trim().is_empty();
        let describe = || Err("write a description first.".to_owned());
        match self {
            Self::Text { prompt } if blank(prompt) => describe(),
            Self::Note { words } if words.chars().count() > MAX_CHARS => {
                Err(format!("keep it under {MAX_CHARS} characters."))
            }
            Self::Board { idea, .. } if blank(idea) => describe(),
            Self::Board { shots, .. } if !(1..=MAX_SHOTS).contains(shots) => {
                Err(format!("plan 1 to {MAX_SHOTS} shots."))
            }
            Self::Film { clips, .. } if clips.is_empty() => Err("choose at least one clip.".into()),
            Self::Image {
                prompt,
                width,
                height,
                set,
                ..
            } => {
                set.validate()?;
                if blank(prompt) {
                    return describe();
                }
                let ok = |side: &u32| (256..=1280).contains(side) && side.is_multiple_of(16);
                if ok(width) && ok(height) {
                    Ok(())
                } else {
                    Err("sides are 256 to 1280 pixels, in steps of 16.".into())
                }
            }
            Self::Svg {
                route,
                prompt,
                from,
                palette,
            } => {
                if *route == SvgRoute::Draw && from.is_some() {
                    return Err("a drawn vector starts from words, not from a picture.".into());
                }
                if from.is_none() && blank(prompt) {
                    return describe();
                }
                if (2..=64).contains(palette) {
                    Ok(())
                } else {
                    Err("use 2 to 64 colours.".into())
                }
            }
            Self::Video {
                prompt,
                seconds,
                looping,
                ..
            } => {
                if blank(prompt) {
                    return describe();
                }
                let most = MAX_SECONDS - u32::from(*looping);
                if (1..=most).contains(seconds) {
                    Ok(())
                } else {
                    Err(format!("a clip like this lasts 1 to {most} seconds."))
                }
            }
            Self::Card { title, .. } if blank(title) => Err("give the card a title.".into()),
            Self::Sound { file, .. } if !sounds::is_name(file) => {
                Err("choose a sound file first.".into())
            }
            Self::Music { prompt, .. } if blank(prompt) => describe(),
            Self::Music { seconds, .. } if !SECONDS_RANGE.contains(seconds) => Err(format!(
                "music lasts {} to {} seconds.",
                SECONDS_RANGE.start(),
                SECONDS_RANGE.end()
            )),
            Self::Voice { line, .. } if blank(line) => Err("write what to say first.".into()),
            Self::Voices { description, line } => {
                let request = VoiceRequest::new(description, line, 0).validate();
                request.map_err(|_| {
                    format!(
                        "describe the voice, and give it a line of up to {MAX_SAMPLE_CHARS} \
                         characters to say."
                    )
                })
            }
            Self::Text { .. }
            | Self::Note { .. }
            | Self::Board { .. }
            | Self::Film { .. }
            | Self::Card { .. }
            | Self::Sound { .. }
            | Self::Music { .. }
            | Self::Voice { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline(json: &serde_json::Value) -> Pipeline {
        serde_json::from_value(serde_json::json!({ "steps": json })).unwrap()
    }

    fn problem(json: &serde_json::Value) -> String {
        pipeline(json).validate().unwrap_err().to_string()
    }

    #[test]
    fn a_whole_chain_is_accepted() {
        let p = pipeline(&serde_json::json!([
            { "id": "lore", "kind": "text", "prompt": "a tiny dragon" },
            { "id": "portrait", "kind": "image", "prompt": "{{lore}}", "width": 1024, "height": 1024 },
            { "id": "token", "kind": "svg", "route": "trace", "from": "portrait", "palette": 12 },
            { "id": "clip", "kind": "video", "prompt": "it yawns", "from": "portrait", "seconds": 4,
              "looping": true, "tier": "draft" },
            { "id": "card", "kind": "card", "title": "Pip", "body": "{{ lore }}", "from": "token" },
        ]));
        assert_eq!(p.validate(), Ok(()));
    }

    #[test]
    fn references_must_point_back_at_the_right_kind() {
        let image = serde_json::json!({ "id": "a", "kind": "image", "prompt": "x", "width": 512, "height": 512 });
        let quoting = |q: &str| serde_json::json!({ "id": "b", "kind": "text", "prompt": q });
        assert!(problem(&serde_json::json!([quoting("{{later}}")])).contains("no earlier step"));
        assert!(problem(&serde_json::json!([quoting("{{b}}")])).contains("no earlier step"));
        assert!(
            problem(&serde_json::json!([image, quoting("{{a}}")])).contains("doesn't write text")
        );
        let card =
            serde_json::json!({ "id": "c", "kind": "card", "title": "t", "body": "", "from": "b" });
        assert!(
            problem(&serde_json::json!([quoting("x"), card])).contains("doesn't make a picture")
        );
    }

    #[test]
    fn a_film_needs_earlier_clips_and_a_clip_can_follow_a_clip() {
        let clip = |id: &str, from: &str| {
            serde_json::json!({ "id": id, "kind": "video", "prompt": "{{look}}", "from": from,
                "seconds": 2, "looping": false, "tier": "draft" })
        };
        let film =
            |clips: &[&str]| serde_json::json!({ "id": "film", "kind": "film", "clips": clips });
        let look = serde_json::json!({ "id": "look", "kind": "note", "words": "ink" });
        let art = serde_json::json!({ "id": "art", "kind": "image", "prompt": "x", "width": 512, "height": 512 });
        let whole = |last| serde_json::json!([look, art, clip("a", "art"), clip("b", "a"), last]);
        let good = pipeline(&whole(film(&["a", "b"])));
        assert_eq!(good.validate(), Ok(()));
        assert_eq!(good.steps[3].kind.uses(), ["a", "look"]);
        assert_eq!(good.steps[4].kind.uses(), ["a", "b"]);
        assert!(problem(&whole(film(&[]))).contains("at least one"));
        assert!(problem(&whole(film(&["art"]))).contains("no earlier clip"));
        let card =
            serde_json::json!({ "id": "c", "kind": "card", "title": "t", "body": "", "from": "a" });
        assert!(problem(&whole(card)).contains("doesn't make a picture"));
    }

    #[test]
    fn a_films_sound_comes_from_earlier_steps() {
        let film = |music: &str, clip: &str, voice: &str| {
            serde_json::json!([
                { "id": "a", "kind": "video", "prompt": "x", "seconds": 2, "looping": false, "tier": "draft" },
                { "id": "tune", "kind": "music", "prompt": "lute", "seconds": 20 },
                { "id": "said", "kind": "voice", "line": "Long ago." },
                { "id": "film", "kind": "film", "clips": ["a"], "music": music,
                  "lines": [{ "clip": clip, "voice": voice }] },
            ])
        };
        let good = pipeline(&film("tune", "a", "said"));
        assert_eq!(good.validate(), Ok(()));
        assert_eq!(good.steps[3].kind.uses(), ["a", "tune", "said"]);
        assert!(problem(&film("said", "a", "said")).contains("no earlier music"));
        assert!(problem(&film("tune", "b", "said")).contains("isn't in the film"));
        assert!(problem(&film("tune", "a", "tune")).contains("no earlier line"));
        let mut twice = film("tune", "a", "said");
        let line = twice[3]["lines"][0].clone();
        twice[3]["lines"].as_array_mut().unwrap().push(line);
        assert!(problem(&twice).contains("only have one line"));
        let mut long = film("tune", "a", "said");
        long[1]["seconds"] = 5.into();
        assert!(problem(&long).contains("10 to 600"));
        for file in ["", "../x.mp3", "tune.mp3"] {
            let own = serde_json::json!([{ "id": "own", "kind": "sound", "file": file }]);
            assert!(problem(&own).contains("choose a sound file"), "{file}");
        }
    }

    #[test]
    fn options_are_checked() {
        let image = |w: u32| serde_json::json!([{ "id": "a", "kind": "image", "prompt": "x", "width": w, "height": 512 }]);
        assert!(problem(&image(500)).contains("steps of 16"));
        assert!(problem(&image(2048)).contains("steps of 16"));
        let clip = |s: u32, l: bool| serde_json::json!([{ "id": "a", "kind": "video", "prompt": "x", "seconds": s, "looping": l, "tier": "final" }]);
        assert_eq!(pipeline(&clip(5, false)).validate(), Ok(()));
        assert!(problem(&clip(5, true)).contains("1 to 4"));
        assert!(problem(&clip(0, false)).contains("1 to 5"));
    }

    #[test]
    fn ids_cannot_leave_the_run_folder() {
        for id in ["../x", "", "A", "a/b", "a.b"] {
            let p = pipeline(&serde_json::json!([{ "id": id, "kind": "text", "prompt": "x" }]));
            assert!(p.validate().is_err(), "{id}");
        }
    }

    #[test]
    fn expansion_is_single_pass_and_leaves_stray_braces() {
        let words = HashMap::from([("a".to_owned(), " {{b}} ".to_owned())]);
        assert_eq!(expand("x {{ a }} y {{", &words), "x {{b}} y {{");
    }
}
