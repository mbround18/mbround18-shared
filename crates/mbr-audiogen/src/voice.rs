//! Voices made from words.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::types::words;
use crate::{Audio, AudioError, AudioFormat, CancellationToken, Result, VoiceDesigner};

/// The longest sample line, in characters. A few seconds is enough to know a voice by, and a
/// longer sample slows down every line read from it.
pub const MAX_SAMPLE_CHARS: usize = 300;

/// A voice to make up.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VoiceRequest {
    /// How it sounds: age, pitch, texture, accent, pace, attitude.
    pub description: String,
    /// What the sample says ([`MAX_SAMPLE_CHARS`] at most).
    pub line: String,
    /// Another seed gives another voice for the same description.
    pub seed: u64,
}

impl VoiceRequest {
    /// A voice that sounds like `description`, heard saying `line`.
    pub fn new(description: impl Into<String>, line: impl Into<String>, seed: u64) -> Self {
        Self {
            description: description.into(),
            line: line.into(),
            seed,
        }
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] naming the first bad one.
    pub fn validate(&self) -> Result<()> {
        words(&self.description, "description")?;
        words(&self.line, "line")?;
        if self.line.chars().count() > MAX_SAMPLE_CHARS {
            return Err(AudioError::Invalid("line"));
        }
        Ok(())
    }
}

/// A voice that was made from words and can be used again for any line.
///
/// It comes from a [`VoiceDesigner`] ([`VoiceProfile::design`]) or from a profile that was saved
/// ([`VoiceProfile::from_json`]). Nothing here takes a recording, so an application can't offer
/// to copy somebody's voice by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct VoiceProfile {
    description: String,
    line: String,
    seed: u64,
    model: String,
    sample: Bytes,
    format: AudioFormat,
}

impl std::fmt::Debug for VoiceProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceProfile")
            .field("model", &self.model)
            .field("seed", &self.seed)
            .field("sample_bytes", &self.sample.len())
            .finish_non_exhaustive()
    }
}

/// How a profile is saved.
#[derive(Serialize, Deserialize)]
struct Saved {
    description: String,
    line: String,
    seed: u64,
    model: String,
    /// The sample, in base64.
    sample: String,
}

impl VoiceProfile {
    /// Has `designer` make up the voice in `request`.
    ///
    /// # Errors
    /// The designer's.
    pub async fn design(
        designer: &dyn VoiceDesigner,
        request: VoiceRequest,
        cancel: CancellationToken,
    ) -> Result<Self> {
        request.validate()?;
        let Audio {
            bytes,
            format,
            model,
            seed,
        } = designer.sample(request.clone(), cancel).await?;
        Ok(Self {
            description: request.description,
            line: request.line,
            seed: seed.unwrap_or(request.seed),
            model,
            sample: bytes,
            format,
        })
    }

    /// Reads a profile saved by [`VoiceProfile::to_json`].
    ///
    /// # Errors
    /// [`AudioError::Invalid`] (`profile`) when it isn't one.
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let bad = AudioError::Invalid("profile");
        let saved: Saved = serde_json::from_slice(json).map_err(|_| bad.clone())?;
        let sample: Bytes = STANDARD
            .decode(&saved.sample)
            .map_err(|_| bad.clone())?
            .into();
        let request = VoiceRequest::new(saved.description, saved.line, saved.seed);
        request.validate().map_err(|_| bad.clone())?;
        Ok(Self {
            description: request.description,
            line: request.line,
            seed: saved.seed,
            model: saved.model,
            format: AudioFormat::sniff(&sample).ok_or(bad)?,
            sample,
        })
    }

    /// The whole profile, sample included, for keeping in a file or a database.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::json!(Saved {
            description: self.description.clone(),
            line: self.line.clone(),
            seed: self.seed,
            model: self.model.clone(),
            sample: STANDARD.encode(&self.sample),
        })
        .to_string()
        .into_bytes()
    }

    /// How it was asked to sound.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// What the sample says.
    #[must_use]
    pub fn line(&self) -> &str {
        &self.line
    }

    /// The seed it was made with.
    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// The model that made it.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The sample, an audio file.
    #[must_use]
    pub const fn sample(&self) -> &Bytes {
        &self.sample
    }

    /// How the sample is encoded.
    #[must_use]
    pub const fn format(&self) -> AudioFormat {
        self.format
    }
}
