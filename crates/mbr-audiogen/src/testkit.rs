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
//! testkit::run_speech_suite(&MemSpeech::new()).await;
//! # }
//! ```

use crate::{
    Audio, AudioError, AudioFormat, CancellationToken, MAX_CHARS, MusicGenerator, MusicRequest,
    Result, SpeechGenerator, SpeechRequest,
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

/// Runs every check that a working speech generator must pass.
///
/// # Panics
/// When a check fails, naming it.
pub async fn run_speech_suite(generator: &dyn SpeechGenerator) {
    let request = || SpeechRequest::new("A small kobold found a very large egg.");
    generator
        .health()
        .await
        .unwrap_or_else(|e| panic!("is_healthy: {e:?}"));
    is_a_sound(
        generator.speak(request(), CancellationToken::new()).await,
        "reads_a_line",
    );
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
