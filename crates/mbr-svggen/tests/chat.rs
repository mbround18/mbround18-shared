//! The chat-completions adapter against a mock server.
#![cfg(feature = "author-chat")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use bytes::Bytes;
use mbr_svggen::author::ChatCompletions;
use mbr_svggen::{CancellationToken, LanguageModel, Message, SvgError};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn ok(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": "stop" }]
    }))
}

async fn server() -> MockServer {
    MockServer::start().await
}

fn model(server: &MockServer) -> ChatCompletions {
    ChatCompletions::builder(format!("{}/v1", server.uri()), "qwen-vl")
        .finish()
        .unwrap()
}

#[tokio::test]
async fn sends_text_and_png_parts_and_reads_the_answer() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ok("hello"))
        .expect(1)
        .mount(&server)
        .await;
    let messages = vec![
        Message::system("rules"),
        Message::user("look").with_png(Bytes::from_static(b"\x89PNG")),
    ];
    let answer = model(&server)
        .complete(messages, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(answer, "hello");
    let request = &server.received_requests().await.unwrap()[0];
    assert!(
        request.headers.get("authorization").is_none(),
        "no key, no header"
    );
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body["model"], "qwen-vl");
    assert_eq!(
        body["messages"][0],
        json!({ "role": "system", "content": "rules" })
    );
    let parts = &body["messages"][1]["content"];
    assert_eq!(parts[0], json!({ "type": "text", "text": "look" }));
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(
        parts[1]["image_url"]["url"],
        "data:image/png;base64,iVBORw=="
    );
}

#[tokio::test]
async fn a_key_is_sent_as_a_bearer_token() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(header("authorization", "Bearer local-secret"))
        .respond_with(ok("hi"))
        .mount(&server)
        .await;
    let model = ChatCompletions::builder(server.uri() + "/v1/", "m")
        .api_key(SecretString::from("local-secret"))
        .finish()
        .unwrap();
    assert!(!format!("{model:?}").contains("local-secret"));
    assert_eq!(
        model
            .complete(vec![Message::user("x")], CancellationToken::new())
            .await
            .unwrap(),
        "hi"
    );
}

#[tokio::test]
async fn errors_map_to_stable_codes() {
    let cases = [
        (ResponseTemplate::new(503), "generator_unreachable"),
        (ResponseTemplate::new(404), "generator_unreachable"),
        (ResponseTemplate::new(400), "bad_output"),
        (
            ResponseTemplate::new(200).set_body_string("not json"),
            "bad_output",
        ),
        (
            ResponseTemplate::new(200).set_body_json(json!({ "choices": [] })),
            "bad_output",
        ),
        (
            ResponseTemplate::new(200).set_body_json(json!({
                "choices": [{ "message": { "content": "<svg" }, "finish_reason": "length" }]
            })),
            "bad_output",
        ),
        (
            ResponseTemplate::new(200).set_delay(Duration::from_secs(5)),
            "timeout",
        ),
    ];
    for (response, code) in cases {
        let server = server().await;
        Mock::given(method("POST"))
            .respond_with(response)
            .mount(&server)
            .await;
        let model = ChatCompletions::builder(server.uri(), "m")
            .timeout(Duration::from_millis(300))
            .finish()
            .unwrap();
        let err = model
            .complete(vec![Message::user("x")], CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.code(), code, "{err:?}");
    }
    let closed = ChatCompletions::builder("http://127.0.0.1:9/v1", "m")
        .finish()
        .unwrap();
    assert_eq!(
        closed
            .complete(vec![Message::user("x")], CancellationToken::new())
            .await
            .unwrap_err(),
        SvgError::Unreachable
    );
}

#[tokio::test]
async fn cancel_wins_over_a_slow_answer() {
    let server = server().await;
    Mock::given(method("POST"))
        .respond_with(ok("late").set_delay(Duration::from_secs(10)))
        .mount(&server)
        .await;
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        trigger.cancel();
    });
    let err = model(&server)
        .complete(vec![Message::user("x")], cancel)
        .await
        .unwrap_err();
    assert_eq!(err, SvgError::Cancelled);
}

#[tokio::test]
async fn health_lists_the_models() {
    let server = server().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header_exists("host"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .mount(&server)
        .await;
    model(&server).health().await.unwrap();
    let down = ChatCompletions::builder("http://127.0.0.1:9/v1", "m")
        .finish()
        .unwrap();
    assert_eq!(down.health().await.unwrap_err(), SvgError::Unreachable);
}

#[test]
fn bad_settings_are_invalid() {
    assert_eq!(
        ChatCompletions::builder("ftp://x", "m")
            .finish()
            .unwrap_err(),
        SvgError::Invalid("base_url")
    );
    assert_eq!(
        ChatCompletions::builder("not a url", "m")
            .finish()
            .unwrap_err(),
        SvgError::Invalid("base_url")
    );
    assert_eq!(
        ChatCompletions::builder("http://localhost:8080/v1", " ")
            .finish()
            .unwrap_err(),
        SvgError::Invalid("model")
    );
}
