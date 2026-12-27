//! The characters and places that films share, and the pictures they are drawn from.
//!
//! Every save adds a revision and nothing is overwritten, so a run made with an earlier one can
//! still be opened and carried on.

use std::collections::BTreeMap;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use bytes::Bytes;
use image::{ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType};
use mbr_audiogen::{Voice, VoiceProfile};
use mbr_storyboard::{Character, Library as Cast, Painting, Place, Scene, Shot, Storyboard};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::pipeline::StepKind;

/// Largest picture file.
pub(crate) const MAX_PICTURE_BYTES: usize = 32 << 20;
/// Longest side a picture is kept at.
const MAX_SIDE: u32 = 1536;
const MAX_FIELD: usize = 1500;

/// A character or place as it was at one revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    /// Which one.
    pub id: Uuid,
    /// The revision to use, counted from 1.
    pub revision: u32,
}

/// One view of a place, as it was at one revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// Which place.
    pub id: Uuid,
    /// The revision to use, counted from 1.
    pub revision: u32,
    /// The view's key.
    pub view: String,
}

/// Something the library keeps.
pub trait Item: Clone + PartialEq + Serialize + DeserializeOwned + Send + Sync {
    /// The folder it is kept in, and what a person calls one.
    const NAMES: (&'static str, &'static str);
    /// Checks it before it is kept, and gives it its key.
    ///
    /// # Errors
    /// What to change, for the person who wrote it.
    fn prepare(&mut self, id: Uuid) -> Result<(), String>;
    /// The pictures it is drawn from.
    fn pictures(&self) -> Vec<&str>;
    /// Since which revision each part that a step can use has been the same. A step that names
    /// that revision, not the newest, stays as it is when something else about it changes.
    fn since(revisions: &[Self]) -> BTreeMap<String, u32>;
}

/// The first of the revisions at the end of the list for which `part` is the same.
fn since<'a, T, P: PartialEq>(revisions: &'a [T], part: impl Fn(&'a T) -> P) -> u32 {
    let same = revisions.last().map_or(0, |last| {
        let now = part(last);
        let same = |r: &&'a T| part(r) == now;
        revisions.iter().rev().take_while(same).count()
    });
    u32::try_from(revisions.len() - same + 1).unwrap_or(u32::MAX)
}

fn short(fields: &[&str]) -> Result<(), String> {
    if fields.iter().any(|f| f.chars().count() > MAX_FIELD) {
        return Err(format!("Keep each box under {MAX_FIELD} characters."));
    }
    Ok(())
}

/// An error of the storyboard crate as a sentence.
fn sentence(error: &mbr_storyboard::Error) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), chars.as_str())
}

impl Item for Character {
    const NAMES: (&'static str, &'static str) = ("characters", "character");

    fn prepare(&mut self, id: Uuid) -> Result<(), String> {
        self.key = id.to_string();
        self.check().map_err(|e| sentence(&e))?;
        short(&[
            &self.name,
            &self.kind,
            &self.looks,
            &self.moves,
            &self.manner,
            &self.voice,
            &self.sounds,
        ])
    }

    fn pictures(&self) -> Vec<&str> {
        let pictures = [&self.sheet, &self.face];
        pictures.into_iter().filter_map(Option::as_deref).collect()
    }

    fn since(revisions: &[Self]) -> BTreeMap<String, u32> {
        BTreeMap::from([
            (
                "look".into(),
                // Words only matter to the painter until there is a picture.
                since(revisions, |c| {
                    let words = c.sheet.is_none().then_some(&c.looks);
                    (&c.name, &c.kind, &c.sheet, words)
                }),
            ),
            (
                // Close-ups are painted from the face.
                "face".into(),
                since(revisions, |c| {
                    let words = c.sheet.is_none().then_some(&c.looks);
                    (&c.name, &c.kind, &c.sheet, &c.face, words)
                }),
            ),
            (
                "move".into(),
                since(revisions, |c| (&c.name, &c.kind, &c.moves, &c.manner)),
            ),
            (
                "voice".into(),
                // The preset isn't heard once they have a voice of their own.
                since(revisions, |c| {
                    let preset = c.voice_profile.is_none().then_some(&c.voice);
                    (preset, &c.voice_profile)
                }),
            ),
        ])
    }
}

impl Item for Place {
    const NAMES: (&'static str, &'static str) = ("places", "place");

    fn prepare(&mut self, id: Uuid) -> Result<(), String> {
        self.key = id.to_string();
        self.check().map_err(|e| sentence(&e))?;
        short(&[&self.name, &self.looks])?;
        if self.views.is_empty() {
            return Err("Give the place a view first.".into());
        }
        for (i, view) in self.views.iter().enumerate() {
            short(&[&view.name, &view.words])?;
            let ok = (1..=40).contains(&view.key.len())
                && view
                    .key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !ok || self.views[..i].iter().any(|v| v.key == view.key) {
                return Err(format!("The view “{}” needs a key of its own.", view.name));
            }
        }
        Ok(())
    }

    fn pictures(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter_map(|v| v.picture.as_deref())
            .collect()
    }

    fn since(revisions: &[Self]) -> BTreeMap<String, u32> {
        let views = revisions.last().map_or(&[][..], |place| &place.views);
        let picture = |place: &Self, key: &str| {
            let view = place.views.iter().find(|v| v.key == key)?;
            let words = || (place.looks.clone(), view.words.clone());
            Some((view.picture.clone(), view.picture.is_none().then(words)))
        };
        views
            .iter()
            .map(|v| (v.key.clone(), since(revisions, |p| picture(p, &v.key))))
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
struct Kept<T> {
    /// Taken off the shelf, but still there for the runs that used it.
    #[serde(default)]
    hidden: bool,
    revisions: Vec<T>,
}

/// The newest revision of something, as the page gets it.
#[derive(Debug, Clone, Serialize)]
pub struct Shown<T> {
    /// Its number.
    pub revision: u32,
    /// Since which revision each part has been the same.
    pub since: BTreeMap<String, u32>,
    /// The thing itself.
    #[serde(flatten)]
    pub item: T,
}

impl<T: Item> Kept<T> {
    fn shown(&self) -> Option<Shown<T>> {
        Some(Shown {
            revision: u32::try_from(self.revisions.len()).ok()?,
            since: T::since(&self.revisions),
            item: self.revisions.last()?.clone(),
        })
    }
}

/// Everything of one type, in memory and in a folder.
struct Shelf<T> {
    dir: PathBuf,
    kept: Mutex<BTreeMap<Uuid, Kept<T>>>,
}

impl<T: Item> Shelf<T> {
    async fn open(library: &Path) -> io::Result<Self> {
        let dir = library.join(T::NAMES.0);
        tokio::fs::create_dir_all(&dir).await?;
        let mut kept = BTreeMap::new();
        let mut entries = tokio::fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let id = path.file_stem().and_then(|s| s.to_str());
            let id = id.and_then(|s| Uuid::parse_str(s).ok());
            let item = serde_json::from_slice(&tokio::fs::read(&path).await?);
            if let (Some(id), Ok(item)) = (id, item) {
                kept.insert(id, item);
            } else {
                tracing::warn!(file = %path.display(), "not a {}; ignored", T::NAMES.1);
            }
        }
        Ok(Self {
            dir,
            kept: Mutex::new(kept),
        })
    }

    async fn list(&self) -> Vec<Shown<T>> {
        let all = self.kept.lock().await;
        all.values()
            .filter(|k| !k.hidden)
            .filter_map(Kept::shown)
            .collect()
    }

    async fn write(&self, id: Uuid, kept: &Kept<T>) -> io::Result<()> {
        let part = self.dir.join(format!("{id}.json.part"));
        tokio::fs::write(&part, serde_json::to_vec_pretty(kept)?).await?;
        tokio::fs::rename(&part, self.dir.join(format!("{id}.json"))).await
    }

    /// Adds a revision, unless nothing changed. `None` when `id` isn't on the shelf.
    async fn save(&self, id: Option<Uuid>, mut item: T) -> Result<Option<Shown<T>>, String> {
        let new = id.is_none();
        // Sorts by time, so the page lists them in the order they were made.
        let id = id.unwrap_or_else(Uuid::now_v7);
        item.prepare(id)?;
        let mut all = self.kept.lock().await;
        let revisions = match all.get(&id) {
            Some(kept) if !kept.hidden => kept.revisions.clone(),
            None if new => Vec::new(),
            _ => return Ok(None),
        };
        let mut kept = Kept {
            hidden: false,
            revisions,
        };
        if kept.revisions.last() != Some(&item) {
            kept.revisions.push(item);
            let saved = self.write(id, &kept).await;
            saved.map_err(|e| format!("The {} can't be saved: {e}", T::NAMES.1))?;
        }
        let shown = kept.shown();
        all.insert(id, kept);
        drop(all);
        Ok(shown)
    }

    async fn hide(&self, id: Uuid) -> io::Result<bool> {
        let mut all = self.kept.lock().await;
        let Some(kept) = all.get_mut(&id).filter(|k| !k.hidden) else {
            return Ok(false);
        };
        kept.hidden = true;
        let saved = self.write(id, kept).await;
        kept.hidden = saved.is_ok();
        drop(all);
        saved.map(|()| true)
    }

    async fn newest(&self, id: Uuid) -> Option<T> {
        let all = self.kept.lock().await;
        all.get(&id)?.revisions.last().cloned()
    }

    async fn revision(&self, id: Uuid) -> Option<u32> {
        let all = self.kept.lock().await;
        all.get(&id)?.shown().map(|shown| shown.revision)
    }

    async fn at(&self, id: Uuid, revision: u32) -> Result<T, String> {
        let at = usize::try_from(revision)
            .ok()
            .and_then(|r| r.checked_sub(1));
        let all = self.kept.lock().await;
        let item = all.get(&id).and_then(|k| k.revisions.get(at?)).cloned();
        drop(all);
        item.ok_or_else(|| format!("That {} isn't in the library any more.", T::NAMES.1))
    }
}

/// Everything on the shelves.
#[derive(Debug, Serialize)]
pub struct Listing {
    /// Oldest first.
    pub characters: Vec<Shown<Character>>,
    /// Oldest first.
    pub places: Vec<Shown<Place>>,
}

/// The characters, places and pictures.
pub struct Library {
    characters: Shelf<Character>,
    places: Shelf<Place>,
    pictures: PathBuf,
    voices: PathBuf,
}

impl Library {
    pub(crate) async fn open(dir: &Path) -> io::Result<Self> {
        let pictures = dir.join("pictures");
        tokio::fs::create_dir_all(&pictures).await?;
        let voices = dir.join("voices");
        tokio::fs::create_dir_all(&voices).await?;
        Ok(Self {
            characters: Shelf::open(dir).await?,
            places: Shelf::open(dir).await?,
            pictures,
            voices,
        })
    }

    /// Everything that hasn't been taken away.
    pub async fn list(&self) -> Listing {
        Listing {
            characters: self.characters.list().await,
            places: self.places.list().await,
        }
    }

    /// Everything on the shelves, for the planner.
    pub(crate) async fn everything(&self) -> Cast {
        let Listing { characters, places } = self.list().await;
        Cast {
            characters: characters.into_iter().map(|c| c.item).collect(),
            places: places.into_iter().map(|p| p.item).collect(),
        }
    }

    fn has_pictures(&self, item: &impl Item) -> Result<(), String> {
        let there = |name: &&str| self.picture(name).is_some_and(|path| path.is_file());
        if item.pictures().iter().all(there) {
            Ok(())
        } else {
            Err("One of its pictures isn't there. Add it again.".into())
        }
    }

    /// Keeps a character: a new one without an `id`. `None` when there is no such character.
    ///
    /// # Errors
    /// What to change, for the person who wrote it.
    pub async fn save_character(
        &self,
        id: Option<Uuid>,
        item: Character,
    ) -> Result<Option<Shown<Character>>, String> {
        self.has_pictures(&item)?;
        let voice = item.voice_profile.as_deref();
        if voice.is_some_and(|name| self.voice_sample(name).is_none_or(|path| !path.is_file())) {
            return Err("Their voice isn't there. Make a new one.".into());
        }
        self.characters.save(id, item).await
    }

    /// Keeps a place: a new one without an `id`. `None` when there is no such place.
    ///
    /// # Errors
    /// What to change, for the person who wrote it.
    pub async fn save_place(
        &self,
        id: Option<Uuid>,
        item: Place,
    ) -> Result<Option<Shown<Place>>, String> {
        self.has_pictures(&item)?;
        self.places.save(id, item).await
    }

    /// Takes a character off the shelf. Runs that used them still can. `false` when there is no
    /// such character.
    ///
    /// # Errors
    /// The change can't be written.
    pub async fn hide_character(&self, id: Uuid) -> io::Result<bool> {
        self.characters.hide(id).await
    }

    /// Takes a place off the shelf, like [`Self::hide_character`].
    ///
    /// # Errors
    /// The change can't be written.
    pub async fn hide_place(&self, id: Uuid) -> io::Result<bool> {
        self.places.hide(id).await
    }

    /// Where a picture is, if `name` is one this server gave out.
    #[must_use]
    pub fn picture(&self, name: &str) -> Option<PathBuf> {
        is_picture(name).then(|| self.pictures.join(name))
    }

    /// Keeps a picture, as a PNG of a size painters can use, and returns its name.
    ///
    /// # Errors
    /// Why not, for the person who added it.
    pub async fn add_picture(&self, bytes: Bytes) -> Result<String, String> {
        let png = tokio::task::spawn_blocking(move || tidy(&bytes)).await;
        let png = png.ok().flatten();
        let png = png.ok_or("That file isn't a PNG or JPEG picture this app can read.")?;
        let name = format!("{}.png", Uuid::new_v4());
        let saved = tokio::fs::write(self.pictures.join(&name), png).await;
        saved.map_err(|e| format!("The picture can't be saved: {e}"))?;
        Ok(name)
    }

    /// Where the sample of a voice is, if `name` is one this server gave out.
    #[must_use]
    pub fn voice_sample(&self, name: &str) -> Option<PathBuf> {
        is_id(name).then(|| self.voices.join(format!("{name}.wav")))
    }

    /// Keeps a voice that a step made, and returns its name.
    pub(crate) async fn add_voice(&self, profile: &Path) -> Result<String, String> {
        let unsaved = |e: io::Error| format!("The voice can't be saved: {e}");
        let json = tokio::fs::read(profile).await.map_err(unsaved)?;
        let voice = VoiceProfile::from_json(&json).map_err(|e| e.to_string())?;
        let name = Uuid::new_v4().to_string();
        let saved = tokio::fs::write(self.voices.join(format!("{name}.json")), json).await;
        saved.map_err(unsaved)?;
        let sample = self.voices.join(format!("{name}.wav"));
        let saved = tokio::fs::write(sample, voice.sample()).await;
        saved.map_err(unsaved)?;
        Ok(name)
    }

    /// The step that makes voices for a character to choose from.
    pub(crate) async fn voices(&self, id: Uuid, line: String) -> Option<StepKind> {
        let who = self.characters.newest(id).await?;
        Some(StepKind::Voices {
            description: who.voice_prompt(),
            line,
        })
    }

    /// The step that says a line as a character sounds now.
    pub(crate) async fn say(&self, id: Uuid, line: String) -> Option<StepKind> {
        let revision = self.characters.revision(id).await?;
        Some(StepKind::Voice {
            line,
            voice: None,
            speaker: Some(Pick { id, revision }),
        })
    }

    /// The step that draws a character's reference sheet.
    pub(crate) async fn sheet(
        &self,
        id: Uuid,
        look: &str,
        like: Option<String>,
    ) -> Option<StepKind> {
        let who = self.characters.newest(id).await?;
        Some(drawing(who.sheet_prompt(look, like.is_some()), like))
    }

    /// The step that draws a character's face, from their sheet unless `like` is something better.
    pub(crate) async fn face(
        &self,
        id: Uuid,
        look: &str,
        like: Option<String>,
    ) -> Option<StepKind> {
        let who = self.characters.newest(id).await?;
        let like = like.or_else(|| who.sheet.clone());
        Some(drawing(who.face_prompt(look, like.is_some()), like))
    }

    /// The step that draws one view of a place.
    pub(crate) async fn view(&self, id: Uuid, view: &str, look: &str) -> Option<StepKind> {
        let place = self.places.newest(id).await?;
        let view = place.view(Some(view)).ok()?;
        Some(drawing(place.view_prompt(view, look), None))
    }

    /// A short film that introduces a character.
    pub(crate) async fn intro(
        &self,
        id: Uuid,
        place: Option<Uuid>,
        look: &str,
    ) -> Option<Storyboard> {
        let who = self.characters.newest(id).await?;
        let place = place.map(|id| id.to_string());
        Some(mbr_storyboard::intro(&who, place.as_deref(), look))
    }

    /// The words and pictures a picture step is painted from. `prompt` has its quotes filled in.
    pub(crate) async fn painting(
        &self,
        prompt: String,
        set: &Set,
    ) -> Result<(String, Vec<Bytes>), String> {
        let painting = if let Some(like) = &set.like {
            Painting {
                prompt,
                references: vec![like.clone()],
            }
        } else if set.is_empty() {
            return Ok((prompt, Vec::new()));
        } else {
            let mut cast = self.cast(&set.cast).await?;
            if let Some(spot) = &set.place {
                let place = self.places.at(spot.id, spot.revision).await?;
                cast.places.push(place);
            }
            let scene = Scene {
                place: set.place.as_ref().map(|spot| spot.id.to_string()),
                light: set.light.clone(),
                ..Scene::default()
            };
            let shot = Shot {
                view: set.place.as_ref().map(|spot| spot.view.clone()),
                close: set.close,
                ..seen(prompt, &set.cast)
            };
            let painting = cast.painting("", &scene, &shot);
            painting.map_err(|e| sentence(&e))?
        };
        let mut pictures = Vec::new();
        for name in &painting.references {
            let gone = || "A picture from the library isn't there any more.".to_owned();
            let bytes = tokio::fs::read(self.picture(name).ok_or_else(gone)?).await;
            pictures.push(bytes.map_err(|_| gone())?.into());
        }
        Ok((painting.prompt, pictures))
    }

    /// What a clip step shows, with how everyone in it moves.
    pub(crate) async fn motion(&self, prompt: String, cast: &[Pick]) -> Result<String, String> {
        if cast.is_empty() {
            return Ok(prompt);
        }
        let shot = Shot {
            motion: prompt.clone(),
            ..seen(prompt, cast)
        };
        let clip = self.cast(cast).await?.clip(&shot);
        clip.map_err(|e| sentence(&e))
    }

    /// The voice of whoever says a line, if they have one.
    pub(crate) async fn voice(&self, who: Option<&Pick>) -> Result<Option<Voice>, String> {
        let Some(who) = who else { return Ok(None) };
        let who = self.characters.at(who.id, who.revision).await?;
        if let Some(name) = who.voice_profile {
            let gone = || format!("The voice of {} isn't there any more.", who.name);
            let path = self.voice_sample(&name).ok_or_else(gone)?;
            let json = tokio::fs::read(path.with_extension("json")).await;
            let profile = VoiceProfile::from_json(&json.map_err(|_| gone())?);
            return profile.map(|p| Some(Voice::Profile(p))).map_err(|_| gone());
        }
        let preset = Some(who.voice).filter(|voice| !voice.trim().is_empty());
        Ok(preset.map(Voice::Preset))
    }

    async fn cast(&self, picks: &[Pick]) -> Result<Cast, String> {
        let mut cast = Cast::default();
        for pick in picks {
            let who = self.characters.at(pick.id, pick.revision).await?;
            cast.characters.push(who);
        }
        Ok(cast)
    }

    /// Whether everything a step takes from the library is there, before any model is loaded.
    pub(crate) async fn check(&self, step: &StepKind) -> Result<(), String> {
        match step {
            StepKind::Image { prompt, set, .. } => {
                self.painting(prompt.clone(), set).await?;
            }
            StepKind::Video { prompt, cast, .. } => {
                self.motion(prompt.clone(), cast).await?;
            }
            StepKind::Voice { speaker, .. } => {
                self.voice(speaker.as_ref()).await?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Who and what a picture is of, beside its words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Set {
    /// Everyone in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cast: Vec<Pick>,
    /// Where it happens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Spot>,
    /// The scene's light and weather.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub light: String,
    /// Whether a face fills the frame.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// A picture from the library to work from, instead of a cast and a place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
}

impl Set {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.light.chars().count() > MAX_FIELD {
            return Err(format!("keep the light under {MAX_FIELD} characters."));
        }
        match &self.like {
            Some(_) if !self.cast.is_empty() || self.place.is_some() => {
                Err("it can start from a picture or from the library, not both.".into())
            }
            Some(name) if !is_picture(name) => Err("choose a picture first.".into()),
            _ => Ok(()),
        }
    }
}

fn seen(picture: String, cast: &[Pick]) -> Shot {
    Shot {
        picture,
        cast: cast.iter().map(|pick| pick.id.to_string()).collect(),
        ..Shot::default()
    }
}

/// A step that draws something for the library, wide enough for three full-length figures.
fn drawing(prompt: String, like: Option<String>) -> StepKind {
    StepKind::Image {
        prompt,
        width: 1152,
        height: 768,
        seed: None,
        set: Set {
            like,
            ..Set::default()
        },
    }
}

/// Whether `name` is one this server could have given a picture.
fn is_picture(name: &str) -> bool {
    name.strip_suffix(".png").is_some_and(is_id)
}

fn is_id(name: &str) -> bool {
    Uuid::parse_str(name).is_ok_and(|uuid| uuid.to_string() == name)
}

/// The picture the right way up, on white where it was see-through, no larger than
/// [`MAX_SIDE`], and without anything else the file carried.
fn tidy(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turned = decoder.orientation().ok()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(turned);
    if picture.width().max(picture.height()) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, FilterType::CatmullRom);
    }
    let mut rgba = picture.to_rgba8();
    for pixel in rgba.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let on_white = |c: u8| {
            let mixed = (u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255;
            u8::try_from(mixed).unwrap_or(u8::MAX)
        };
        pixel.0 = [on_white(r), on_white(g), on_white(b), 255];
    }
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::from(rgba)
        .to_rgb8()
        .write_to(&mut png, ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_goes_stale_only_when_the_part_it_uses_changes() {
        let who = |looks: &str, voice: &str, sheet: &str| Character {
            looks: looks.into(),
            voice: voice.into(),
            sheet: Some(sheet.into()),
            ..Character::default()
        };
        let revisions = [
            who("orange", "a", "1"),
            who("orange", "b", "2"),
            who("red", "b", "2"),
            who("red", "a", "2"),
        ];
        let since = Character::since(&revisions);
        assert_eq!((since["look"], since["move"], since["voice"]), (2, 1, 4));
        let mut seen = revisions[3].clone();
        seen.face = Some("3".into());
        let since = Character::since(&[revisions.to_vec(), vec![seen]].concat());
        assert_eq!((since["look"], since["face"]), (2, 5));
        // With a voice of their own, the preset can change without a line being read again.
        let mut own = revisions[3].clone();
        own.voice_profile = Some("v".into());
        let mut preset = own.clone();
        preset.voice = "c".into();
        let since = Character::since(&[revisions.to_vec(), vec![own, preset]].concat());
        assert_eq!((since["look"], since["voice"]), (2, 5));
    }

    #[test]
    fn a_see_through_picture_lands_on_white() {
        let clear = image::RgbaImage::from_pixel(2000, 10, image::Rgba([0, 0, 0, 0]));
        let mut png = Cursor::new(Vec::new());
        clear.write_to(&mut png, ImageFormat::Png).expect("png");
        let kept = image::load_from_memory(&tidy(png.get_ref()).expect("kept")).expect("read");
        assert_eq!((kept.width(), kept.to_rgb8()[(0, 0)].0), (1536, [255; 3]));
        assert!(tidy(b"<svg/>").is_none());
    }
}
