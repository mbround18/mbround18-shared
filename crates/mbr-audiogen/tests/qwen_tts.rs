//! `QwenTts` against two pretend servers.
#![cfg(all(feature = "qwen-tts", feature = "testkit"))]
#![allow(clippy::unwrap_used)]

use mbr_audiogen::{
    AudioError, CancellationToken, QwenTts, SpeechGenerator, SpeechRequest, VoiceDesigner,
    VoiceProfile, VoiceRequest, testkit,
};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WAV: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "ok" })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/audio/speech"))
        .and(body_partial_json(
            json!({ "response_format": "wav", "language": "English" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(WAV, "audio/wav"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/audio/voices"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    server
}

fn adapter(design: &MockServer, read: &MockServer) -> QwenTts {
    QwenTts::builder(design.uri(), read.uri()).finish().unwrap()
}

/// The JSON of every POST the server got, with its path.
async fn posts(server: &MockServer) -> Vec<(String, Value)> {
    let all = server.received_requests().await.unwrap();
    all.iter()
        .filter(|r| r.method.as_str() == "POST")
        .map(|r| (r.url.path().to_owned(), r.body_json().unwrap()))
        .collect()
}

#[tokio::test]
async fn it_conforms() {
    let (design, read) = (server().await, server().await);
    let qwen = adapter(&design, &read);
    testkit::run_voice_suite(&qwen, &qwen).await;
    testkit::run_speech_suite(&qwen).await;
}

#[tokio::test]
async fn a_voice_is_made_on_one_server_and_taught_to_the_other() {
    let (design, read) = (server().await, server().await);
    let qwen = adapter(&design, &read);
    // Larger than the server takes, and it would read a negative number as "any".
    let request = VoiceRequest::new("old and gruff", "Hello there.", u64::MAX);
    let profile = VoiceProfile::design(&qwen, request, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(profile.seed(), 0x7fff_ffff);
    let made = &posts(&design).await[0].1;
    assert_eq!(made["instructions"], "old and gruff");
    assert_eq!(made["input"], "Hello there.");
    assert_eq!(made["seed"], 0x7fff_ffff);
    assert!(made.get("voice").is_none());

    let line = SpeechRequest::new("Run!").with_profile(profile);
    for request in [line.clone(), line.with_seed(5)] {
        qwen.speak(request, CancellationToken::new()).await.unwrap();
    }
    let said = posts(&read).await;
    let paths: Vec<_> = said.iter().map(|(path, _)| path.as_str()).collect();
    let (taught, spoken) = ("/v1/audio/voices", "/v1/audio/speech");
    assert_eq!(paths, [taught, spoken, taught, spoken]);
    assert_eq!(said[0].1["ref_text"], "Hello there.");
    assert_eq!(said[0].1["wav_b64"], "UklGRgQAAABXQVZF");
    assert_eq!(said[0].1["name"], said[1].1["voice"]);
    assert_eq!(said[0].1["name"], said[2].1["name"]);
    assert_eq!(
        (&said[1].1["seed"], &said[3].1["seed"]),
        (&json!(0x7fff_ffff), &json!(5))
    );
}

#[tokio::test]
async fn it_has_no_presets_and_says_which_server_is_down() {
    let up = server().await;
    let gone = "http://127.0.0.1:9";
    let qwen = QwenTts::builder(up.uri(), gone).finish().unwrap();
    for request in [
        SpeechRequest::new("x"),
        SpeechRequest::new("x").with_voice("bm_george"),
    ] {
        let result = qwen.speak(request, CancellationToken::new()).await;
        assert_eq!(result, Err(AudioError::Unsupported));
    }
    assert_eq!(VoiceDesigner::health(&qwen).await, Ok(()));
    let down = Err(AudioError::Unreachable);
    assert_eq!(SpeechGenerator::health(&qwen).await, down);
    let bad = QwenTts::builder("ftp://x", gone).finish().unwrap_err();
    assert_eq!(bad, AudioError::Invalid("base_url"));
}
