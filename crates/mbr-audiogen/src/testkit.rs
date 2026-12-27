//! The conformance suites every adapter must pass, written against the ports.
//!
//! Each check panics with a message naming it.
//!
//! ```no_run
//! # #[cfg(feature = "mem")]
//! # async fn demo() {
//! use mbr_audiogen::{MemMusic, MemSpeech, testkit};
//!
//! testkit::run_music_suite(&MemMusic::new()).await;
//! let speech = MemSpeech::new();
//! testkit::run_speech_suite(&speech).await;
//! testkit::run_voice_suite(&speech, &speech).await;
//! # }
//! ```

use bytes::Bytes;

use crate::{
    Audio, AudioError, AudioFormat, AudioFuture, CancellationToken, MAX_CHARS, MAX_SAMPLE_CHARS,
    MusicGenerator, MusicRequest, Result, SpeechGenerator, SpeechRequest, VoiceDesigner,
    VoiceProfile, VoiceRequest,
};

/// Runs every check that a working music generator must pass.
///
/// # Panics
/// When a check fails, naming it.
pub async fn run_music_suite(generator: &dyn MusicGenerator) {
    let request = || MusicRequest::new("slow, warm lute and strings", 10).with_seed(7);
    generator
        .health()
        .await
        .unwrap_or_else(|e| panic!("is_healthy: {e:?}"));
    is_a_sound(
        generator.compose(request(), CancellationToken::new()).await,
        "makes_music",
    );
    for bad in [
        MusicRequest::new("  ", 10),
        MusicRequest::new("x".repeat(MAX_CHARS + 1), 10),
        MusicRequest::new("x", 9),
        MusicRequest::new("x", 601),
    ] {
        let result = generator.compose(bad, CancellationToken::new()).await;
        is_refused(&result);
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    is_cancelled(&generator.compose(request(), cancel).await);
}

/// Runs every check that a working speech generator must pass. One that reads only in made voices
/// may answer [`AudioError::Unsupported`] to a line without one; run [`run_voice_suite`] too.
///
/// # Panics
/// When a check fails, naming it.
pub async fn run_speech_suite(generator: &dyn SpeechGenerator) {
    let request = || SpeechRequest::new("A small kobold found a very large egg.");
    generator
        .health()
        .await
        .unwrap_or_else(|e| panic!("is_healthy: {e:?}"));
    let plain = generator.speak(request(), CancellationToken::new()).await;
    let has_presets = plain != Err(AudioError::Unsupported);
    if has_presets {
        is_a_sound(plain, "reads_a_line");
    }
    let made = generator
        .speak(
            request().with_profile(made_up().await),
            CancellationToken::new(),
        )
        .await;
    if made == Err(AudioError::Unsupported) {
        assert!(has_presets, "reads_a_line: in no voice at all");
    } else {
        is_a_sound(made, "reads_a_made_voice_or_says_it_cannot");
    }
    match generator.voices().await {
        Err(AudioError::Unsupported) => {}
        Err(e) => panic!("lists_usable_voices: {e:?}"),
        Ok(voices) => {
            let first = voices
                .first()
                .unwrap_or_else(|| panic!("lists_usable_voices: none"));
            is_a_sound(
                generator
                    .speak(request().with_voice(first), CancellationToken::new())
                    .await,
                "lists_usable_voices",
            );
        }
    }
    for bad in [
        SpeechRequest::new(" "),
        SpeechRequest::new("x".repeat(MAX_CHARS + 1)),
        SpeechRequest::new("x").with_voice(""),
        SpeechRequest::new("x").with_voice("../voice"),
    ] {
        let result = generator.speak(bad, CancellationToken::new()).await;
        is_refused(&result);
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    is_cancelled(&generator.speak(request(), cancel).await);
}

/// Runs every check that a working voice maker must pass, with a generator that reads in its
/// voices.
///
/// # Panics
/// When a check fails, naming it.
pub async fn run_voice_suite(designer: &dyn VoiceDesigner, reader: &dyn SpeechGenerator) {
    let request = || VoiceRequest::new("an old, gravelly man", "I know this road well.", 7);
    designer
        .health()
        .await
        .unwrap_or_else(|e| panic!("is_healthy: {e:?}"));
    is_a_sound(
        designer.sample(request(), CancellationToken::new()).await,
        "makes_a_sample",
    );
    let profile = VoiceProfile::design(designer, request(), CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("makes_a_voice: {e:?}"));
    assert_eq!(
        (profile.description(), profile.line(), profile.seed()),
        ("an old, gravelly man", "I know this road well.", 7),
        "makes_a_voice: it isn't the one asked for"
    );
    let loaded = VoiceProfile::from_json(&profile.to_json());
    assert_eq!(loaded, Ok(profile.clone()), "keeps_a_voice");
    let line = SpeechRequest::new("A small kobold found a very large egg.").with_profile(profile);
    is_a_sound(
        reader.speak(line, CancellationToken::new()).await,
        "reads_in_a_made_voice",
    );
    for bad in [
        VoiceRequest::new(" ", "x", 1),
        VoiceRequest::new("x".repeat(MAX_CHARS + 1), "x", 1),
        VoiceRequest::new("x", "", 1),
        VoiceRequest::new("x", "x".repeat(MAX_SAMPLE_CHARS + 1), 1),
    ] {
        is_refused(&designer.sample(bad, CancellationToken::new()).await);
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    is_cancelled(&designer.sample(request(), cancel).await);
}

/// A profile that no real model made, to see what a generator does with one.
async fn made_up() -> VoiceProfile {
    struct Click;
    impl VoiceDesigner for Click {
        fn label(&self) -> String {
            "click".to_owned()
        }
        fn health(&self) -> AudioFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn sample(
            &self,
            _request: VoiceRequest,
            _cancel: CancellationToken,
        ) -> AudioFuture<'_, Result<Audio>> {
            Box::pin(async { Audio::new(silence(), "click", None) })
        }
    }
    let request = VoiceRequest::new("a quiet voice", "Hush.", 1);
    VoiceProfile::design(&Click, request, CancellationToken::new())
        .await
        .unwrap_or_else(|e| panic!("testkit: {e:?}"))
}

/// A second of silence: 16 kHz, 16-bit, mono WAV.
fn silence() -> Bytes {
    let mut wav = b"RIFF\x24\x7d\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00".to_vec();
    wav.extend_from_slice(b"\x80\x3e\x00\x00\x00\x7d\x00\x00\x02\x00\x10\x00data\x00\x7d\x00\x00");
    wav.resize(44 + 32_000, 0);
    wav.into()
}

fn is_a_sound(result: Result<Audio>, check: &str) {
    let audio = result.unwrap_or_else(|e| panic!("{check}: {e:?}"));
    assert_eq!(
        AudioFormat::sniff(&audio.bytes),
        Some(audio.format),
        "{check}: the format isn't what the bytes are"
    );
    assert!(!audio.model.is_empty(), "{check}: names no model");
}

fn is_refused(result: &Result<Audio>) {
    assert!(
        matches!(result, Err(AudioError::Invalid(_))),
        "refuses_bad_requests: {:?}",
        result.as_ref().map(|a| a.format)
    );
}

fn is_cancelled(result: &Result<Audio>) {
    assert!(
        matches!(result, Err(AudioError::Cancelled)),
        "cancels_before_start: {:?}",
        result.as_ref().map(|a| a.format)
    );
}
