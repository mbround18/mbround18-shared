//! Generators that play tones, for tests and local development.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::Bytes;

use crate::{
    Audio, AudioError, AudioFuture, CancellationToken, MusicGenerator, MusicRequest, Result,
    SpeechGenerator, SpeechRequest, Voice, VoiceDesigner, VoiceRequest, music_span, speech_span,
    traced, voice_span,
};

const RATE: u32 = 16_000;

#[derive(Debug, Clone, Default)]
struct Switch(Arc<AtomicBool>);

impl Switch {
    fn check(&self) -> Result<()> {
        if self.0.load(Ordering::SeqCst) {
            Err(AudioError::Unreachable)
        } else {
            Ok(())
        }
    }
}

/// A slow arpeggio of the requested length. Can be switched to be unreachable.
#[derive(Debug, Clone, Default)]
pub struct MemMusic(Switch);

impl MemMusic {
    /// A generator that answers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes every call fail with [`AudioError::Unreachable`] (or answer again).
    pub fn set_unreachable(&self, down: bool) {
        self.0.0.store(down, Ordering::SeqCst);
    }
}

impl MusicGenerator for MemMusic {
    fn label(&self) -> String {
        "mem".to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(async { self.0.check() })
    }

    fn compose(
        &self,
        request: MusicRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(music_span("mem"), &cancel, async {
                request.validate()?;
                self.0.check()?;
                let notes = [220, 277, 330, 440, 330, 277];
                let tune = wav(request.seconds * RATE, |i| {
                    let note = usize::try_from(i / (RATE / 2)).unwrap_or(0) % notes.len();
                    notes[note]
                });
                Audio::new(tune, "mem", request.seed)
            })
            .await
        })
    }
}

/// A beep for every word, a third of a second each, at the voice's pitch. It makes voices too: a
/// description and seed always give the same pitch. Can be switched to be unreachable.
#[derive(Debug, Clone, Default)]
pub struct MemSpeech(Switch);

impl MemSpeech {
    /// A generator that answers, with the voices `low` and `high`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes every call fail with [`AudioError::Unreachable`] (or answer again).
    pub fn set_unreachable(&self, down: bool) {
        self.0.0.store(down, Ordering::SeqCst);
    }
}

impl SpeechGenerator for MemSpeech {
    fn label(&self) -> String {
        "mem".to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(async { self.0.check() })
    }

    fn voices(&self) -> AudioFuture<'_, Result<Vec<String>>> {
        Box::pin(async {
            self.0.check()?;
            Ok(vec!["low".to_owned(), "high".to_owned()])
        })
    }

    fn speak(
        &self,
        request: SpeechRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(speech_span("mem"), &cancel, async {
                request.validate()?;
                self.0.check()?;
                let tone = match &request.voice {
                    Some(Voice::Preset(name)) if name == "high" => 880,
                    Some(Voice::Profile(made)) => pitch(made.description(), made.seed()),
                    _ => 440,
                };
                Audio::new(beeps(&request.text, tone), "mem", request.seed)
            })
            .await
        })
    }
}

impl VoiceDesigner for MemSpeech {
    fn label(&self) -> String {
        "mem".to_owned()
    }

    fn health(&self) -> AudioFuture<'_, Result<()>> {
        Box::pin(async { self.0.check() })
    }

    fn sample(
        &self,
        request: VoiceRequest,
        cancel: CancellationToken,
    ) -> AudioFuture<'_, Result<Audio>> {
        Box::pin(async move {
            traced(voice_span("mem"), &cancel, async {
                request.validate()?;
                self.0.check()?;
                let tone = pitch(&request.description, request.seed);
                Audio::new(beeps(&request.line, tone), "mem", Some(request.seed))
            })
            .await
        })
    }
}

/// 120 to 819 Hz.
fn pitch(description: &str, seed: u64) -> u32 {
    let mix = |sum: u64, byte: u8| sum.wrapping_mul(31).wrapping_add(byte.into());
    let sum = description.bytes().fold(seed, mix);
    120 + u32::try_from(sum % 700).unwrap_or(0)
}

/// One beep a word, quiet for the last quarter of each.
fn beeps(text: &str, tone: u32) -> Bytes {
    let words = u32::try_from(text.split_whitespace().count()).unwrap_or(1);
    let beep = RATE / 3;
    wav(
        words * beep,
        |i| {
            if i % beep < beep / 4 * 3 { tone } else { 0 }
        },
    )
}

/// A mono 16-bit WAV of square waves; `hz` gives each sample's pitch, 0 for silence.
fn wav(samples: u32, hz: impl Fn(u32) -> u32) -> Bytes {
    let size = samples * 2;
    let mut out = Vec::with_capacity(44 + samples as usize * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + size).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size.to_le_bytes());
    for i in 0..samples {
        let level: i16 = match hz(i) {
            0 => 0,
            pitch if ((i % RATE) * pitch * 2 / RATE).is_multiple_of(2) => 3000,
            _ => -3000,
        };
        out.extend_from_slice(&level.to_le_bytes());
    }
    out.into()
}
