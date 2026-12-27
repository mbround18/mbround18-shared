//! Requests and results.

use std::ops::RangeInclusive;

use bytes::Bytes;

use crate::{AudioError, Result, VoiceProfile};

/// The longest prompt or line, in characters.
pub const MAX_CHARS: usize = 2000;
/// How long a piece of music can be, in seconds.
pub const SECONDS_RANGE: RangeInclusive<u32> = 10..=600;

/// A piece of instrumental music.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MusicRequest {
    /// The mood, style and instruments.
    pub prompt: String,
    /// The length to aim for ([`SECONDS_RANGE`]). A model may land a little off it.
    pub seconds: u32,
    /// For a similar result again, where the model allows it.
    pub seed: Option<u64>,
}

impl MusicRequest {
    /// `seconds` of music that sounds like `prompt`.
    pub fn new(prompt: impl Into<String>, seconds: u32) -> Self {
        Self {
            prompt: prompt.into(),
            seconds,
            seed: None,
        }
    }

    /// Ask for the same result again.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] naming the first bad one.
    pub fn validate(&self) -> Result<()> {
        words(&self.prompt, "prompt")?;
        if !SECONDS_RANGE.contains(&self.seconds) {
            return Err(AudioError::Invalid("seconds"));
        }
        Ok(())
    }
}

/// Who reads a line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Voice {
    /// One of the generator's own, by name.
    Preset(String),
    /// One made from words.
    Profile(VoiceProfile),
}

/// Something to read aloud.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpeechRequest {
    /// The words.
    pub text: String,
    /// Who reads it; the generator's default when `None`. A generator that can't read in a
    /// [`Voice::Profile`] answers [`AudioError::Unsupported`], never another voice.
    pub voice: Option<Voice>,
    /// For the same reading again, where the model allows it.
    pub seed: Option<u64>,
}

impl SpeechRequest {
    /// `text` in the default voice.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            voice: None,
            seed: None,
        }
    }

    /// Read it in this preset voice.
    #[must_use]
    pub fn with_voice(mut self, voice: impl Into<String>) -> Self {
        self.voice = Some(Voice::Preset(voice.into()));
        self
    }

    /// Read it in this made voice.
    #[must_use]
    pub fn with_profile(mut self, profile: VoiceProfile) -> Self {
        self.voice = Some(Voice::Profile(profile));
        self
    }

    /// Ask for the same reading again.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Checks every field.
    ///
    /// # Errors
    /// [`AudioError::Invalid`] naming the first bad one.
    pub fn validate(&self) -> Result<()> {
        words(&self.text, "text")?;
        match &self.voice {
            Some(Voice::Preset(voice)) if !is_voice(voice) => Err(AudioError::Invalid("voice")),
            _ => Ok(()),
        }
    }
}

pub(crate) fn words(text: &str, field: &'static str) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
        return Err(AudioError::Invalid(field));
    }
    Ok(())
}

/// Voice names are plain identifiers, so they can't smuggle a path or a blend expression.
fn is_voice(voice: &str) -> bool {
    (1..=64).contains(&voice.len())
        && voice
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// How a sound is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioFormat {
    /// RIFF WAVE.
    Wav,
    /// MPEG layer III.
    Mp3,
}

impl AudioFormat {
    /// The file extension, without a dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
        }
    }

    /// Tells the format from the first bytes; `None` for anything else.
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'A',
                b'V',
                b'E',
                ..,
            ] => Some(Self::Wav),
            [b'I', b'D', b'3', ..] => Some(Self::Mp3),
            [0xff, second, ..] if second & 0xe0 == 0xe0 => Some(Self::Mp3),
            _ => None,
        }
    }
}

/// A finished sound.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Audio {
    /// The encoded file.
    pub bytes: Bytes,
    /// How it is encoded.
    pub format: AudioFormat,
    /// What made it.
    pub model: String,
    /// The seed used, when the generator has one.
    pub seed: Option<u64>,
}

impl Audio {
    /// A sound made by `model`.
    ///
    /// # Errors
    /// [`AudioError::BadOutput`] when the bytes aren't WAV or MP3.
    pub fn new(bytes: Bytes, model: impl Into<String>, seed: Option<u64>) -> Result<Self> {
        let format = AudioFormat::sniff(&bytes)
            .ok_or_else(|| AudioError::BadOutput("not a WAV or MP3 file".to_owned()))?;
        Ok(Self {
            bytes,
            format,
            model: model.into(),
            seed,
        })
    }
}
