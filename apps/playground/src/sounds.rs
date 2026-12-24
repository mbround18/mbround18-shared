//! Recordings people add: checked, then kept under a name the server chose.

use std::path::PathBuf;

use bytes::Bytes;
use mbr_ffmpeg::{FailureCode, Ffmpeg};
use serde::Serialize;
use uuid::Uuid;

/// Largest recording.
pub(crate) const MAX_BYTES: usize = 100 << 20;

/// What can be added, and how it is served.
const KINDS: [(&str, &str); 7] = [
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("flac", "audio/flac"),
    ("ogg", "audio/ogg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("aiff", "audio/aiff"),
];

/// Every extension a recording can have.
pub(crate) fn extensions() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|(extension, _)| *extension)
}

/// The content type of a recording's extension.
pub(crate) fn content_type(extension: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(e, _)| *e == extension)
        .map(|(_, content_type)| *content_type)
}

/// The extension in a name this server gave out: a lowercase UUID, a dot and a known kind.
fn kind(file: &str) -> Option<&'static str> {
    let (id, extension) = file.split_once('.')?;
    let ours = Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id);
    extensions().find(|e| ours && *e == extension)
}

/// Whether `file` is a name this server could have given out.
pub(crate) fn is_name(file: &str) -> bool {
    kind(file).is_some()
}

/// A recording that was kept.
#[derive(Debug, Clone, Serialize)]
pub struct Upload {
    /// What to call it from now on.
    pub file: String,
    /// Its length.
    pub ms: u32,
}

/// The folder of recordings.
#[derive(Debug, Clone)]
pub struct Sounds {
    dir: PathBuf,
}

impl Sounds {
    pub(crate) const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Where `file` is, if it is a name this server gave out.
    #[must_use]
    pub fn path(&self, file: &str) -> Option<PathBuf> {
        is_name(file).then(|| self.dir.join(file))
    }

    pub(crate) async fn read(&self, file: &str) -> Result<(&'static str, Bytes), String> {
        let gone = || "The sound file isn't there any more. Add it again.".to_owned();
        let extension = kind(file).ok_or_else(gone)?;
        let bytes = tokio::fs::read(self.dir.join(file)).await;
        Ok((extension, bytes.map_err(|_| gone())?.into()))
    }

    /// Keeps `bytes` if they are a recording. `name` is only looked at for its extension.
    ///
    /// # Errors
    /// Why not, for the person who added it.
    pub async fn add(&self, name: &str, bytes: &[u8]) -> Result<Upload, String> {
        let typed = name
            .rsplit_once('.')
            .map_or_else(String::new, |(_, e)| e.to_ascii_lowercase());
        let typed = match typed.as_str() {
            "aif" => "aiff",
            "oga" | "opus" => "ogg",
            "mp4" => "m4a",
            other => other,
        };
        let Some(extension) = extensions().find(|e| *e == typed) else {
            let known: Vec<_> = extensions().collect();
            return Err(format!("Use one of these: {}.", known.join(", ")));
        };
        let unsaved = |e: std::io::Error| format!("The sound file can't be saved: {e}");
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(unsaved)?;
        let file = format!("{}.{extension}", Uuid::new_v4());
        let path = self.dir.join(&file);
        tokio::fs::write(&path, bytes).await.map_err(unsaved)?;
        match Ffmpeg::default().sound_length(&path).await {
            Ok(ms) => Ok(Upload { file, ms }),
            Err(e) => {
                // Written just above, and nothing refers to it.
                let _ = tokio::fs::remove_file(&path).await;
                Err(if e.code == FailureCode::ToolUnavailable {
                    "Adding sound needs ffmpeg. Install it with `sudo apt install ffmpeg`.".into()
                } else {
                    "That file isn't a recording this app can read.".into()
                })
            }
        }
    }
}
