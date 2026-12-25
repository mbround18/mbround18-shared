//! `SpeechApi` against a pretend speech server.
#![cfg(all(feature = "speech-api", feature = "testkit", feature = "mem"))]
#![allow(clippy::unwrap_used)]

use mbr_audiogen::{
    AudioError, AudioFormat, CancellationToken, SpeechApi, SpeechGenerator as _, SpeechRequest,
    VoiceProfile, VoiceRequest, testkit,
};
use secrecy::SecretString;
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WAV: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    server
}

async fn speaks(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/v1/audio/speech"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(WAV, "audio/wav"))
        .mount(server)
        .await;
}

fn generator(server: &MockServer) -> SpeechApi {
    SpeechApi::builder(format!("{}/v1", server.uri()), "kokoro", "bm_george")
        .finish()
        .unwrap()
}

#[tokio::test]
async fn it_conforms_with_and_without_a_voice_list() {
    let server = server().await;
    speaks(&server).await;
    testkit::run_speech_suite(&generator(&server)).await;
    Mock::given(path("/v1/audio/voices"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "voices": [{ "id": "af_heart", "name": "x" }, "am_adam"] })),
        )
        .mount(&server)
        .await;
    let generator = generator(&server);
    testkit::run_speech_suite(&generator).await;
    assert_eq!(generator.voices().await.unwrap(), ["af_heart", "am_adam"]);
}

#[tokio::test]
async fn a_line_is_read_in_the_voice_asked_for() {
    let server = server().await;
    for (voice, text) in [("bm_george", "one"), ("af_heart", "two")] {
        Mock::given(path("/v1/audio/speech"))
            .and(header("authorization", "Bearer hush"))
            .and(body_partial_json(json!({
                "model": "kokoro", "voice": voice, "input": text, "response_format": "wav"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_raw(WAV, "audio/wav"))
            .expect(1)
            .mount(&server)
            .await;
    }
    let generator = SpeechApi::builder(format!("{}/v1/", server.uri()), "kokoro", "bm_george")
        .api_key(SecretString::from("hush"))
        .finish()
        .unwrap();
    assert!(!format!("{generator:?}").contains("hush"));
    for request in [
        SpeechRequest::new("one"),
        SpeechRequest::new("two").with_voice("af_heart"),
    ] {
        let line = generator
            .speak(request, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(line.format, AudioFormat::Wav);
    }
}

#[tokio::test]
async fn a_made_voice_is_refused_rather_than_swapped_for_a_preset() {
    let server = server().await;
    speaks(&server).await;
    let mem = mbr_audiogen::MemSpeech::new();
    let request = VoiceRequest::new("old", "Hello.", 1);
    let profile = VoiceProfile::design(&mem, request, CancellationToken::new());
    let line = SpeechRequest::new("x").with_profile(profile.await.unwrap());
    let result = generator(&server)
        .speak(line, CancellationToken::new())
        .await;
    assert_eq!(result, Err(AudioError::Unsupported));
}

#[tokio::test]
async fn errors_keep_their_codes() {
    for (code, body, want) in [
        (400, "no such voice", "bad_output"),
        (503, "loading", "generator_unreachable"),
        (200, "<html>", "bad_output"),
    ] {
        let server = server().await;
        Mock::given(path("/v1/audio/speech"))
            .respond_with(ResponseTemplate::new(code).set_body_string(body))
            .mount(&server)
            .await;
        let failed = generator(&server)
            .speak(SpeechRequest::new("x"), CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(failed.code(), want, "{code}");
    }
    assert_eq!(
        SpeechApi::builder("ftp://x", "kokoro", "v")
            .finish()
            .unwrap_err(),
        AudioError::Invalid("base_url")
    );
}
