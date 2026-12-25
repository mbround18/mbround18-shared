//! The in-memory generators pass the suites.
#![cfg(all(feature = "mem", feature = "testkit"))]

use std::sync::Arc;

use mbr_audiogen::{
    AudioError, CancellationToken, DesignerHealth, MemMusic, MemSpeech, MusicGenerator as _,
    MusicHealth, MusicRequest, SpeechGenerator as _, SpeechHealth, SpeechRequest, VoiceProfile,
    VoiceRequest, testkit,
};
use mbr_health::{HealthCheck as _, Status};

#[tokio::test]
async fn they_conform() {
    testkit::run_music_suite(&MemMusic::new()).await;
    let speech = MemSpeech::new();
    testkit::run_speech_suite(&speech).await;
    testkit::run_voice_suite(&speech, &speech).await;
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
    assert_eq!(SpeechHealth(Arc::new(speech.clone())).check().await, down);
    assert_eq!(DesignerHealth(Arc::new(speech)).check().await, down);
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

#[tokio::test]
async fn a_made_voice_keeps_its_pitch_and_no_two_seeds_share_one() {
    let mem = MemSpeech::new();
    let make = |seed| {
        let request = VoiceRequest::new("a gruff dwarf", "One two.", seed);
        VoiceProfile::design(&mem, request, CancellationToken::new())
    };
    let (one, two) = (make(1).await.unwrap(), make(2).await.unwrap());
    let say = |profile: &VoiceProfile| {
        let line = SpeechRequest::new("One two.").with_profile(profile.clone());
        mem.speak(line, CancellationToken::new())
    };
    assert_eq!(say(&one).await.unwrap().bytes, one.sample());
    assert_ne!(one.sample(), two.sample());
}

#[test]
fn what_was_not_saved_by_a_profile_is_refused() {
    let wav = "UklGRgQAAABXQVZF";
    let saved = |line: &str, sample: &str| {
        let json = serde_json::json!({
            "description": "old", "line": line, "seed": 1, "model": "m", "sample": sample
        });
        VoiceProfile::from_json(json.to_string().as_bytes())
    };
    let good = saved("Hello.", wav).unwrap();
    assert!(!format!("{good:?}").contains("Hello"), "{good:?}");
    let bad = Err(AudioError::Invalid("profile"));
    for (line, sample) in [("", wav), ("Hello.", "???"), ("Hello.", "AAAA")] {
        assert_eq!(saved(line, sample), bad);
    }
    assert_eq!(VoiceProfile::from_json(b"RIFF"), bad);
}
