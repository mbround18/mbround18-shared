//! The in-memory generators pass the suites.
#![cfg(all(feature = "mem", feature = "testkit"))]

use std::sync::Arc;

use mbr_audiogen::{
    AudioError, CancellationToken, MemMusic, MemSpeech, MusicGenerator as _, MusicHealth,
    MusicRequest, SpeechHealth, testkit,
};
use mbr_health::{HealthCheck as _, Status};

#[tokio::test]
async fn they_conform() {
    testkit::run_music_suite(&MemMusic::new()).await;
    testkit::run_speech_suite(&MemSpeech::new()).await;
}

#[tokio::test]
async fn a_generator_that_is_down_says_so() {
    let (music, speech) = (MemMusic::new(), MemSpeech::new());
    assert_eq!(
        MusicHealth(Arc::new(music.clone())).check().await,
        Status::Up
    );
    music.set_unreachable(true);
    speech.set_unreachable(true);
    let down = Status::down("generator_unreachable");
    assert_eq!(MusicHealth(Arc::new(music.clone())).check().await, down);
    assert_eq!(SpeechHealth(Arc::new(speech)).check().await, down);
    let result = music
        .compose(MusicRequest::new("a tune", 10), CancellationToken::new())
        .await;
    assert_eq!(result, Err(AudioError::Unreachable));
}

#[tokio::test]
async fn music_is_as_long_as_asked() {
    let tune = MemMusic::new()
        .compose(MusicRequest::new("a tune", 12), CancellationToken::new())
        .await
        .unwrap();
    // 16 kHz, 16-bit, mono, after a 44-byte header.
    assert_eq!(tune.bytes.len(), 44 + 12 * 32_000);
}
