//! `MemoryOutbox`, the `DynMailer` wrapper and the `mail.send` span.
#![cfg(feature = "mem")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use mbr_health::{HealthCheck, Status};
use mbr_mail::{DynMailer, MailError, Mailbox, Mailer, MemoryOutbox, Message};

fn message(to: &str, subject: &str) -> Message {
    let to: Mailbox = to.parse().unwrap();
    Message::new([to], subject, "Body").unwrap()
}

// Carried over from the original crate's unit test.
#[tokio::test]
async fn a_memory_outbox_keeps_what_was_sent() {
    let outbox = MemoryOutbox::new();
    outbox.send(message("a@example.test", "Hi")).await.unwrap();
    assert_eq!(outbox.sent()[0].to()[0].email(), "a@example.test");
}

#[tokio::test]
async fn messages_come_back_in_send_order() {
    let outbox = MemoryOutbox::new();
    for i in 0..5 {
        outbox
            .send(message(&format!("u{i}@example.test"), &format!("#{i}")))
            .await
            .unwrap();
    }
    let subjects: Vec<_> = outbox
        .sent()
        .iter()
        .map(|m| m.subject().to_owned())
        .collect();
    assert_eq!(subjects, ["#0", "#1", "#2", "#3", "#4"]);
}

#[tokio::test]
async fn fail_next_fails_exactly_one_send_and_records_nothing_for_it() {
    let outbox = MemoryOutbox::new();
    outbox.fail_next(MailError::Send {
        retryable: true,
        reason: "relay down".into(),
    });
    let err = outbox
        .send(message("a@example.test", "first"))
        .await
        .unwrap_err();
    assert!(err.is_retryable());
    assert_eq!(outbox.sent().len(), 0);

    outbox
        .send(message("a@example.test", "second"))
        .await
        .unwrap();
    assert_eq!(outbox.sent().len(), 1);
    assert_eq!(outbox.sent()[0].subject(), "second");
}

#[tokio::test]
async fn queued_failures_are_used_in_order() {
    let outbox = MemoryOutbox::new();
    outbox.fail_next(MailError::Config("one".into()));
    outbox.fail_next(MailError::Address("two".into()));
    assert!(matches!(
        outbox.send(message("a@example.test", "x")).await,
        Err(MailError::Config(_))
    ));
    assert!(matches!(
        outbox.send(message("a@example.test", "x")).await,
        Err(MailError::Address(_))
    ));
    outbox.send(message("a@example.test", "x")).await.unwrap();
}

#[tokio::test]
async fn a_dyn_mailer_shares_the_outbox_and_reports_health() {
    let outbox = MemoryOutbox::new();
    let mailer = DynMailer::new(outbox.clone());
    assert_eq!(mailer.name(), "memory");
    mailer.send(message("a@example.test", "Hi")).await.unwrap();
    mailer
        .clone()
        .send(message("b@example.test", "Hi"))
        .await
        .unwrap();
    assert_eq!(outbox.sent().len(), 2);
    assert_eq!(HealthCheck::name(&mailer), "mail");
    assert_eq!(mailer.check().await, Status::Up);
    assert_eq!(outbox.check().await, Status::Up);
}

/// Records every span name and field the `mail.send` span carries.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<String>>>);

struct Visitor<'a>(&'a mut Vec<String>);

impl tracing::field::Visit for Visitor<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push(format!("{}={value:?}", field.name()));
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.push(format!("{}={value}", field.name()));
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        _id: &tracing::span::Id,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let mut out = self.0.lock().unwrap();
        out.push(format!("span={}", attrs.metadata().name()));
        attrs.record(&mut Visitor(&mut out));
        drop(out);
    }
    fn on_record(
        &self,
        _id: &tracing::span::Id,
        values: &tracing::span::Record<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        values.record(&mut Visitor(&mut self.0.lock().unwrap()));
    }
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        event.record(&mut Visitor(&mut self.0.lock().unwrap()));
    }
}

#[tokio::test]
async fn the_send_span_has_provider_count_and_outcome_but_no_content() {
    use tracing_subscriber::layer::SubscriberExt;

    let capture = Capture::default();
    let subscriber = tracing_subscriber::registry().with(capture.clone());
    keep_callsites_interested();
    let _guard = tracing::subscriber::set_default(subscriber);

    let outbox = MemoryOutbox::new();
    let to: Vec<Mailbox> = vec![
        "Secret Name <secret-person@example.test>".parse().unwrap(),
        "other@example.test".parse().unwrap(),
    ];
    let m = Message::new(to, "Private subject", "Private body")
        .unwrap()
        .with_html("<b>Private html</b>");
    outbox.send(m.clone()).await.unwrap();
    outbox.fail_next(MailError::Send {
        retryable: false,
        reason: "nope".into(),
    });
    outbox.send(m).await.unwrap_err();

    let seen = capture.0.lock().unwrap().clone();
    let joined = seen.join("\n");
    assert!(seen.iter().any(|s| s == "span=mail.send"), "{joined}");
    assert!(seen.iter().any(|s| s == "mail.provider=memory"), "{joined}");
    assert!(seen.iter().any(|s| s == "mail.recipients=2"), "{joined}");
    assert!(seen.iter().any(|s| s == "outcome=sent"), "{joined}");
    assert!(seen.iter().any(|s| s == "outcome=failed"), "{joined}");
    for secret in ["secret-person", "Secret Name", "example.test", "Private"] {
        assert!(
            !joined.contains(secret),
            "{secret} leaked into tracing:\n{joined}"
        );
    }
}

/// Keeps one always-interested subscriber registered for the whole process.
///
/// `tracing` caches, per callsite, whether any registered subscriber is interested. A callsite
/// first reached on a thread with no subscriber can cache "never" at the moment another thread
/// installs its own, and that thread's capture then misses the event. With this one held, the
/// cache can only say "always", so each thread's own default decides. It is nobody's default,
/// so it records nothing and leaves the global default free.
fn keep_callsites_interested() {
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::registry()));
}
