//! `ResendMailer` against a wiremock Resend API.
#![cfg(feature = "resend")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_health::{HealthCheck, Status};
use mbr_mail::{Attachment, MailError, Mailbox, Mailer, Message, ResendConfig, ResendMailer};
use secrecy::SecretString;
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "re_live_TOPSECRET_123";

fn mailer(server: &MockServer) -> ResendMailer {
    let from: Mailbox = "App <no-reply@example.test>".parse().unwrap();
    let cfg = ResendConfig::new(SecretString::from(KEY), from).base_url(server.uri());
    ResendMailer::new(cfg).expect("resend mailer")
}

fn message() -> Message {
    let to: Vec<Mailbox> = vec![
        "a@example.test".parse().unwrap(),
        "Bee <b@example.test>".parse().unwrap(),
    ];
    Message::new(to, "Welcome", "Hello there").unwrap()
}

#[tokio::test]
async fn posts_the_message_with_a_bearer_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(header("authorization", format!("Bearer {KEY}").as_str()))
        .and(header("content-type", "application/json"))
        .and(body_json(json!({
            "from": "App <no-reply@example.test>",
            "to": ["a@example.test", "Bee <b@example.test>"],
            "subject": "Welcome",
            "text": "Hello there",
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "abc"})))
        .expect(1)
        .mount(&server)
        .await;

    let m = mailer(&server);
    assert_eq!(Mailer::name(&m), "resend");
    m.send(message()).await.expect("sent");
}

#[tokio::test]
async fn html_is_sent_only_when_present() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "App <no-reply@example.test>",
            "to": ["a@example.test", "Bee <b@example.test>"],
            "subject": "Welcome",
            "text": "Hello there",
            "html": "<p>Hello there</p>",
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    mailer(&server)
        .send(message().with_html("<p>Hello there</p>"))
        .await
        .expect("sent");
}

#[tokio::test]
async fn a_rejection_is_not_retryable_and_never_shows_the_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "statusCode": 422,
            "name": "validation_error",
            "message": format!("bad key {KEY} for a@example.test"),
        })))
        .mount(&server)
        .await;
    let err = mailer(&server).send(message()).await.unwrap_err();
    assert!(
        matches!(
            err,
            MailError::Send {
                retryable: false,
                ..
            }
        ),
        "{err:?}"
    );
    let shown = format!("{err} {err:?}");
    assert!(shown.contains("422"), "{shown}");
    assert!(shown.contains("validation_error"), "{shown}");
    assert!(!shown.contains("TOPSECRET"), "{shown}");
    assert!(!shown.contains("a@example.test"), "{shown}");
}

#[tokio::test]
async fn rate_limits_and_server_errors_are_retryable() {
    for status in [429, 500, 503] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let err = mailer(&server).send(message()).await.unwrap_err();
        assert!(err.is_retryable(), "{status}: {err:?}");
        assert!(!format!("{err} {err:?}").contains("TOPSECRET"));
    }
}

#[tokio::test]
async fn an_unreachable_api_is_retryable_and_never_shows_the_key() {
    // wiremock pools its servers, so a dropped MockServer still answers; use a closed port.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let from: Mailbox = "a@example.test".parse().unwrap();
    let cfg = ResendConfig::new(SecretString::from(KEY), from)
        .base_url(format!("http://127.0.0.1:{port}"));
    let err = ResendMailer::new(cfg)
        .unwrap()
        .send(message())
        .await
        .unwrap_err();
    assert!(err.is_retryable(), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("TOPSECRET"));
}

#[tokio::test]
async fn health_is_config_only() {
    let server = MockServer::start().await;
    let m = mailer(&server);
    assert_eq!(HealthCheck::name(&m), "mail");
    assert_eq!(m.check().await, Status::Up);
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

#[test]
fn bad_configuration_is_caught_at_construction() {
    let from: Mailbox = "a@example.test".parse().unwrap();
    let empty = ResendConfig::new(SecretString::from("  "), from.clone());
    assert!(matches!(
        ResendMailer::new(empty),
        Err(MailError::Config(_))
    ));

    let plain = ResendConfig::new(SecretString::from(KEY), from.clone())
        .base_url("http://api.example.test");
    let err = ResendMailer::new(plain).unwrap_err();
    assert!(matches!(err, MailError::Config(_)), "{err:?}");

    let garbage = ResendConfig::new(SecretString::from(KEY), from).base_url("not a url");
    let err = ResendMailer::new(garbage).unwrap_err();
    assert!(!format!("{err} {err:?}").contains("TOPSECRET"));
}

#[test]
fn config_debug_redacts_the_key() {
    let from: Mailbox = "a@example.test".parse().unwrap();
    let cfg = ResendConfig::new(SecretString::from(KEY), from);
    assert!(!format!("{cfg:?}").contains("TOPSECRET"));
}

fn full_message() -> Message {
    let mb = |s: &str| s.parse::<Mailbox>().unwrap();
    Message::new([mb("a@example.test")], "Welcome", "Hello there")
        .unwrap()
        .with_html("<img src=\"cid:logo\">")
        .with_from(mb("Sales <sales@example.test>"))
        .with_reply_to(mb("Visitor <v@example.test>"))
        .with_cc([mb("c@example.test")])
        .unwrap()
        .with_bcc([mb("hidden@example.test")])
        .unwrap()
        .with_in_reply_to("<2@example.test>")
        .unwrap()
        .with_references(["<1@example.test>", "<2@example.test>"])
        .unwrap()
        .with_header("X-Kind", "alert")
        .unwrap()
        .with_attachment(
            Attachment::new("logo.png", "image/png", b"png".to_vec())
                .unwrap()
                .inline("logo")
                .unwrap(),
        )
        .unwrap()
        .with_attachment(Attachment::new("quote.pdf", "application/pdf", b"pdf".to_vec()).unwrap())
        .unwrap()
}

// The other tests match the whole body, so they prove unset fields are left out.
#[tokio::test]
async fn every_field_is_posted_and_the_messages_reply_to_wins() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "Sales <sales@example.test>",
            "to": ["a@example.test"],
            "cc": ["c@example.test"],
            "bcc": ["hidden@example.test"],
            "reply_to": "Visitor <v@example.test>",
            "subject": "Welcome",
            "text": "Hello there",
            "html": "<img src=\"cid:logo\">",
            "headers": {
                "In-Reply-To": "<2@example.test>",
                "References": "<1@example.test> <2@example.test>",
                "X-Kind": "alert",
            },
            "attachments": [
                {"filename": "logo.png", "content": "cG5n", "content_type": "image/png", "content_id": "logo"},
                {"filename": "quote.pdf", "content": "cGRm", "content_type": "application/pdf"},
            ],
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let cfg = ResendConfig::new(
        SecretString::from(KEY),
        "App <no-reply@example.test>".parse().unwrap(),
    )
    .reply_to("ours@example.test".parse().unwrap())
    .base_url(server.uri());
    ResendMailer::new(cfg)
        .unwrap()
        .send(full_message())
        .await
        .expect("sent");
}
