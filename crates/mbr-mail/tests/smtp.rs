//! `SmtpMailer` against a tiny fake SMTP server on 127.0.0.1.
#![cfg(feature = "smtp")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use mbr_health::{HealthCheck, Status};
use mbr_mail::{
    Attachment, MailError, Mailbox, Mailer, Message, SmtpConfig, SmtpMailer, SmtpSecurity,
};
use secrecy::SecretString;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

/// What the fake server saw: every command line plus the DATA payloads.
#[derive(Clone, Default)]
struct Seen {
    commands: Arc<Mutex<Vec<String>>>,
    data: Arc<Mutex<Vec<String>>>,
}

/// Behaviour knobs for the fake server.
#[derive(Clone, Copy, Default)]
struct Script {
    /// Answer `RCPT TO` with this code instead of 250.
    rcpt_reply: Option<u16>,
    /// Advertise `AUTH PLAIN LOGIN` in the EHLO reply.
    auth: bool,
}

/// Start the fake server; returns its port. It serves connections until the test ends.
async fn fake_smtp(script: Script, seen: Seen) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            tokio::spawn(async move {
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 fake ESMTP\r\n").await.unwrap();
                while let Ok(Some(line)) = lines.next_line().await {
                    seen.commands.lock().unwrap().push(line.clone());
                    let verb = line
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase();
                    let reply: String = match verb.as_str() {
                        "EHLO" if script.auth => "250-fake\r\n250 AUTH PLAIN LOGIN\r\n".into(),
                        "EHLO" | "HELO" => "250 fake\r\n".into(),
                        "AUTH" => "235 2.7.0 ok\r\n".into(),
                        "RCPT" => script.rcpt_reply.map_or_else(
                            || "250 ok\r\n".into(),
                            |code| format!("{code} no such user\r\n"),
                        ),
                        "DATA" => {
                            write.write_all(b"354 go ahead\r\n").await.unwrap();
                            let mut body = String::new();
                            while let Ok(Some(l)) = lines.next_line().await {
                                if l == "." {
                                    break;
                                }
                                body.push_str(&l);
                                body.push('\n');
                            }
                            seen.data.lock().unwrap().push(body);
                            "250 queued\r\n".into()
                        }
                        "QUIT" => {
                            write.write_all(b"221 bye\r\n").await.unwrap();
                            return;
                        }
                        _ => "250 ok\r\n".into(),
                    };
                    write.write_all(reply.as_bytes()).await.unwrap();
                }
            });
        }
    });
    port
}

fn from() -> Mailbox {
    "App <no-reply@example.test>".parse().unwrap()
}

fn message() -> Message {
    let to: Vec<Mailbox> = vec![
        "a@example.test".parse().unwrap(),
        "b@example.test".parse().unwrap(),
    ];
    Message::new(to, "Welcome", "Hello there").unwrap()
}

// Carried over from the original crate's unit test: bad URLs and senders fail at startup.
#[test]
fn bad_configuration_is_caught_at_startup() {
    assert!(matches!(
        SmtpMailer::new(SmtpConfig::new("not a url", from())),
        Err(MailError::Config(_))
    ));
    assert!(matches!(
        "not an address".parse::<Mailbox>(),
        Err(MailError::Address(_))
    ));
    assert!(SmtpMailer::new(SmtpConfig::new("smtp://localhost:1025", from())).is_ok());
}

#[test]
fn plaintext_is_only_for_loopback() {
    let security = |url: &str| {
        SmtpMailer::new(SmtpConfig::new(url, from()))
            .unwrap()
            .security()
    };
    assert_eq!(security("smtp://localhost:1025"), SmtpSecurity::Plaintext);
    assert_eq!(security("smtp://127.0.0.1:1025"), SmtpSecurity::Plaintext);
    assert_eq!(security("smtp://[::1]:1025"), SmtpSecurity::Plaintext);
    assert_eq!(
        security("smtp://localhost:1025?tls=required"),
        SmtpSecurity::StartTls
    );
    assert_eq!(
        security("smtp://mail.example.test:587"),
        SmtpSecurity::StartTls
    );
    assert_eq!(security("smtp://10.0.0.5"), SmtpSecurity::StartTls);
    assert_eq!(
        security("smtps://mail.example.test"),
        SmtpSecurity::ImplicitTls
    );
}

#[test]
fn urls_with_credentials_or_odd_schemes_are_refused() {
    let err = SmtpMailer::new(SmtpConfig::new(
        "smtps://user:pa55word@mail.example.test",
        from(),
    ))
    .unwrap_err();
    assert!(matches!(err, MailError::Config(_)), "{err:?}");
    assert!(!format!("{err} {err:?}").contains("pa55word"));

    let err = SmtpMailer::new(SmtpConfig::new("http://mail.example.test", from())).unwrap_err();
    assert!(matches!(err, MailError::Config(_)), "{err:?}");

    let err =
        SmtpMailer::new(SmtpConfig::new("smtp://mail.example.test?tls=none", from())).unwrap_err();
    assert!(matches!(err, MailError::Config(_)), "{err:?}");
}

#[test]
fn config_debug_redacts_the_password() {
    let cfg = SmtpConfig::new("smtp://localhost:1025", from())
        .credentials("app", SecretString::from("hunter2-smtp"));
    assert!(!format!("{cfg:?}").contains("hunter2"));
}

#[tokio::test]
async fn the_fake_server_receives_the_message() {
    let seen = Seen::default();
    let port = fake_smtp(Script::default(), seen.clone()).await;
    let mailer =
        SmtpMailer::new(SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from())).unwrap();
    assert_eq!(Mailer::name(&mailer), "smtp");
    mailer.send(message()).await.expect("sent");

    let commands = seen.commands.lock().unwrap().clone();
    assert!(
        commands
            .iter()
            .any(|c| c == "MAIL FROM:<no-reply@example.test>"),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(|c| c == "RCPT TO:<a@example.test>"),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(|c| c == "RCPT TO:<b@example.test>"),
        "{commands:?}"
    );
    let data = seen.data.lock().unwrap().join("");
    assert!(data.contains("Subject: Welcome"), "{data}");
    assert!(data.contains("Hello there"), "{data}");
    assert!(data.contains("From: App <no-reply@example.test>"), "{data}");
    assert!(!data.contains("text/html"), "{data}");
}

#[tokio::test]
async fn html_makes_a_multipart_alternative() {
    let seen = Seen::default();
    let port = fake_smtp(Script::default(), seen.clone()).await;
    let mailer =
        SmtpMailer::new(SmtpConfig::new(format!("smtp://localhost:{port}"), from())).unwrap();
    mailer
        .send(message().with_html("<p>Hello there</p>"))
        .await
        .expect("sent");
    let data = seen.data.lock().unwrap().join("");
    assert!(data.contains("multipart/alternative"), "{data}");
    assert!(data.contains("text/html"), "{data}");
    assert!(data.contains("text/plain"), "{data}");
}

#[tokio::test]
async fn credentials_are_used_and_never_shown_in_errors() {
    let seen = Seen::default();
    let port = fake_smtp(
        Script {
            auth: true,
            rcpt_reply: Some(550),
        },
        seen.clone(),
    )
    .await;
    let cfg = SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from())
        .credentials("app", SecretString::from("hunter2-smtp"));
    let err = SmtpMailer::new(cfg)
        .unwrap()
        .send(message())
        .await
        .unwrap_err();
    assert!(
        seen.commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("AUTH")),
        "the client authenticated"
    );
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
    assert!(shown.contains("550"), "{shown}");
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(!shown.contains("a@example.test"), "{shown}");
}

#[tokio::test]
async fn a_temporary_rejection_is_retryable() {
    let port = fake_smtp(
        Script {
            rcpt_reply: Some(451),
            ..Script::default()
        },
        Seen::default(),
    )
    .await;
    let mailer =
        SmtpMailer::new(SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from())).unwrap();
    let err = mailer.send(message()).await.unwrap_err();
    assert!(err.is_retryable(), "{err:?}");
}

#[tokio::test]
async fn required_starttls_refuses_a_server_without_it() {
    let seen = Seen::default();
    let port = fake_smtp(Script::default(), seen.clone()).await;
    let mailer = SmtpMailer::new(SmtpConfig::new(
        format!("smtp://127.0.0.1:{port}?tls=required"),
        from(),
    ))
    .unwrap();
    mailer.send(message()).await.unwrap_err();
    assert!(
        !seen
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("MAIL")),
        "no mail goes out in plaintext"
    );
}

#[tokio::test]
async fn health_is_up_while_the_relay_answers() {
    let port = fake_smtp(Script::default(), Seen::default()).await;
    let mailer =
        SmtpMailer::new(SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from())).unwrap();
    assert_eq!(HealthCheck::name(&mailer), "mail");
    assert_eq!(mailer.check().await, Status::Up);
}

#[tokio::test]
async fn health_is_down_when_the_relay_is_gone() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mailer =
        SmtpMailer::new(SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from())).unwrap();
    assert!(matches!(mailer.check().await, Status::Down(_)));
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
        .with_attachment(
            Attachment::new("quote.pdf", "application/pdf", vec![0xff, 0xfe, 0xfd]).unwrap(),
        )
        .unwrap()
}

async fn sent(
    cfg: impl FnOnce(SmtpConfig) -> SmtpConfig,
    message: Message,
) -> (Vec<String>, String) {
    let seen = Seen::default();
    let port = fake_smtp(Script::default(), seen.clone()).await;
    let cfg = cfg(SmtpConfig::new(format!("smtp://127.0.0.1:{port}"), from()));
    SmtpMailer::new(cfg)
        .unwrap()
        .send(message)
        .await
        .expect("sent");
    let commands = seen.commands.lock().unwrap().clone();
    let data = seen.data.lock().unwrap().join("");
    (commands, data)
}

#[tokio::test]
async fn every_field_reaches_the_relay_and_bcc_stays_hidden() {
    let ours = |cfg: SmtpConfig| cfg.reply_to("ours@example.test".parse().unwrap());
    let (commands, data) = sent(ours, full_message()).await;
    for command in [
        "MAIL FROM:<sales@example.test>",
        "RCPT TO:<a@example.test>",
        "RCPT TO:<c@example.test>",
        "RCPT TO:<hidden@example.test>",
    ] {
        assert!(commands.iter().any(|c| c == command), "{commands:?}");
    }
    for part in [
        "From: Sales <sales@example.test>",
        "Reply-To: Visitor <v@example.test>",
        "Cc: c@example.test",
        "In-Reply-To: <2@example.test>",
        "References: <1@example.test> <2@example.test>",
        "X-Kind: alert",
        "multipart/mixed",
        "multipart/related",
        "multipart/alternative",
        "Content-ID: <logo>",
        "image/png",
        "application/pdf",
        "quote.pdf",
        "//79",
    ] {
        assert!(data.contains(part), "missing {part}: {data}");
    }
    assert!(!data.contains("hidden@"), "{data}");
    assert!(!data.to_lowercase().contains("bcc"), "{data}");
    assert!(
        !data.contains("ours@"),
        "the message's Reply-To wins: {data}"
    );
}

#[tokio::test]
async fn unset_fields_are_left_out() {
    let (_, data) = sent(|cfg| cfg, message()).await;
    for part in ["Reply-To", "Cc:", "In-Reply-To", "References", "multipart"] {
        assert!(!data.contains(part), "{part}: {data}");
    }
}
