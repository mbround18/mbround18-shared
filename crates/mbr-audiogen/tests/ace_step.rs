//! `AceStep` against a pretend `ace-server`.
#![cfg(all(feature = "ace-step", feature = "testkit"))]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use mbr_audiogen::{
    AceStep, AudioError, AudioFormat, CancellationToken, MusicGenerator as _, MusicRequest, testkit,
};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn generator(server: &MockServer) -> AceStep {
    AceStep::builder(server.uri())
        .poll(Duration::from_millis(5))
        .timeout(Duration::from_secs(5))
        .finish()
        .unwrap()
}

async fn status(server: &MockServer, id: &str, status: &str) {
    Mock::given(method("GET"))
        .and(path("/job"))
        .and(query_param("id", id))
        .respond_with(answer(json!({ "status": status })))
        .with_priority(9)
        .mount(server)
        .await;
}

async fn submit(server: &MockServer, at: &str, id: &str, body: Value) {
    Mock::given(method("POST"))
        .and(path(at))
        .and(body_partial_json(body))
        .respond_with(answer(json!({ "id": id })))
        .mount(server)
        .await;
}

async fn result(server: &MockServer, id: &str, template: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/job"))
        .and(query_param("id", id))
        .and(query_param("result", "1"))
        .respond_with(template)
        .with_priority(1)
        .mount(server)
        .await;
}

/// A latent part first, with bytes that aren't text, then the audio.
fn multipart() -> ResponseTemplate {
    let mut body = b"--cut\r\nContent-Type: application/octet-stream\r\n\r\n\xff\x00\r\n".to_vec();
    body.extend_from_slice(b"\r\n--cut\r\nContent-Type: audio/mpeg\r\n\r\nID3tune\r\n\r\nmore");
    body.extend_from_slice(b"\r\n--cut--\r\n");
    ResponseTemplate::new(200).set_body_raw(body, "multipart/mixed; boundary=cut")
}

async fn working() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/health"))
        .respond_with(answer(json!({ "status": "ok" })))
        .mount(&server)
        .await;
    submit(
        &server,
        "/lm",
        "1",
        json!({ "lyrics": "[Instrumental]", "duration": 10, "seed": 7 }),
    )
    .await;
    // Still going the first time it is asked.
    Mock::given(path("/job"))
        .and(query_param("id", "1"))
        .respond_with(answer(json!({ "status": "running" })))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(&server)
        .await;
    status(&server, "1", "done").await;
    result(
        &server,
        "1",
        answer(json!([{ "caption": "lute", "seed": 7, "bpm": 90, "audio_codes": "x" }])),
    )
    .await;
    // The plan is handed on whole.
    submit(
        &server,
        "/synth",
        "2",
        json!({ "bpm": 90, "audio_codes": "x", "output_format": "mp3" }),
    )
    .await;
    status(&server, "2", "done").await;
    result(&server, "2", multipart()).await;
    server
}

#[tokio::test]
async fn it_conforms() {
    testkit::run_music_suite(&generator(&working().await)).await;
}

#[tokio::test]
async fn a_piece_is_planned_then_played() {
    let server = working().await;
    let tune = generator(&server)
        .compose(
            MusicRequest::new("lute", 10).with_seed(7),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(&tune.bytes[..], b"ID3tune\r\n\r\nmore");
    assert_eq!(tune.format, AudioFormat::Mp3);
    assert_eq!(tune.seed, Some(7));
}

#[tokio::test]
async fn a_failed_job_is_bad_output() {
    let server = MockServer::start().await;
    submit(&server, "/lm", "1", json!({})).await;
    status(&server, "1", "failed").await;
    let made = generator(&server)
        .compose(MusicRequest::new("lute", 10), CancellationToken::new())
        .await;
    assert!(matches!(made, Err(AudioError::BadOutput(_))), "{made:?}");
}

#[tokio::test]
async fn cancelling_stops_the_job_on_the_server() {
    let server = MockServer::start().await;
    submit(&server, "/lm", "1", json!({})).await;
    status(&server, "1", "running").await;
    Mock::given(method("POST"))
        .and(path("/job"))
        .and(query_param("cancel", "1"))
        .respond_with(answer(json!({ "status": "cancelled" })))
        .mount(&server)
        .await;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    let made = generator(&server)
        .compose(MusicRequest::new("lute", 10), cancel)
        .await;
    assert_eq!(made, Err(AudioError::Cancelled));
    let cancelled = async {
        loop {
            let seen = server.received_requests().await.unwrap();
            if seen
                .iter()
                .any(|r| r.method == "POST" && r.url.query() == Some("id=1&cancel=1"))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), cancelled)
        .await
        .expect("the server was never told");
}

#[tokio::test]
async fn nothing_listening_is_unreachable() {
    let server = MockServer::start().await;
    let gone = generator(&server);
    drop(server);
    assert_eq!(gone.health().await, Err(AudioError::Unreachable));
    assert!(AceStep::builder("file:///etc").finish().is_err());
}
