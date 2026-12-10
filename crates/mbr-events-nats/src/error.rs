//! `async-nats` error families → [`EventsError`].
//!
//! Every mapping names the operation and the `async-nats` error kind. None includes a server
//! URL, a credential or a payload. `async-nats` error text is kept, but passed through
//! [`redact_urls`] first: since 0.53 some of it names the server URL, which can carry
//! `user:password@`.

use std::time::Duration;

use async_nats::jetstream::context::{CreateStreamError, GetStreamError, PublishError};
use async_nats::jetstream::context::{CreateStreamErrorKind, GetStreamErrorKind, PublishErrorKind};
use async_nats::jetstream::stream::{ConsumerError, ConsumerErrorKind};
use async_nats::{ConnectError, ConnectErrorKind};
use mbr_events_core::EventsError;

/// `JetStream` API error code for "stream not found".
pub(crate) const STREAM_NOT_FOUND: u64 = 10059;
/// `JetStream` API error code for "consumer not found".
#[allow(dead_code, reason = "used by the consumer loop in Phase 4")]
pub(crate) const CONSUMER_NOT_FOUND: u64 = 10014;

/// Replace every `scheme://...` token in `text` with `<server>`, so error text never carries a
/// server URL or the credentials embedded in one. A token ends at whitespace, a quote, a comma
/// or a closing bracket.
pub(crate) fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let start = rest[..at]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
            .map_or(0, |i| i + 1);
        if start == at {
            out.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        let tail = &rest[at + 3..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ')' | ']' | '>'))
            .unwrap_or(tail.len());
        out.push_str(&rest[..start]);
        out.push_str("<server>");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn connect(err: &ConnectError, timeout: Duration) -> EventsError {
    match err.kind() {
        ConnectErrorKind::ServerParse => EventsError::config("invalid NATS server address"),
        ConnectErrorKind::Authentication | ConnectErrorKind::AuthorizationViolation => {
            EventsError::config("NATS authentication failed")
        }
        ConnectErrorKind::Tls => EventsError::config(format!(
            "NATS TLS setup failed: {}",
            redact_urls(&err.to_string())
        )),
        ConnectErrorKind::Configuration => EventsError::config(format!(
            "invalid NATS connect options: {}",
            redact_urls(&err.to_string())
        )),
        ConnectErrorKind::TimedOut => EventsError::Timeout(timeout),
        ConnectErrorKind::Dns | ConnectErrorKind::Io | ConnectErrorKind::MaxReconnects => {
            EventsError::unavailable(format!("nats connect: {}", redact_urls(&err.to_string())))
        }
    }
}

pub(crate) fn publish(err: &PublishError, subject: &str, timeout: Duration) -> EventsError {
    match err.kind() {
        PublishErrorKind::TimedOut => EventsError::Timeout(timeout),
        PublishErrorKind::StreamNotFound => {
            EventsError::unavailable(format!("no JetStream stream accepts subject {subject}"))
        }
        PublishErrorKind::MaxPayloadExceeded => EventsError::config(format!(
            "message on {subject} exceeds the server max_payload"
        )),
        PublishErrorKind::WrongLastMessageId
        | PublishErrorKind::WrongLastSequence
        | PublishErrorKind::BrokenPipe
        | PublishErrorKind::MaxAckPending
        | PublishErrorKind::Other => EventsError::unavailable(format!("nats publish: {err}")),
    }
}

pub(crate) fn get_stream(err: &GetStreamError, name: &str) -> EventsError {
    match err.kind() {
        GetStreamErrorKind::EmptyName | GetStreamErrorKind::InvalidStreamName => {
            EventsError::config(format!("invalid stream name {name:?}"))
        }
        GetStreamErrorKind::JetStream(js) => jetstream(&js, "stream info"),
        GetStreamErrorKind::Request => EventsError::unavailable(format!("stream info: {err}")),
    }
}

pub(crate) fn is_stream_not_found(err: &GetStreamError) -> bool {
    matches!(err.kind(), GetStreamErrorKind::JetStream(js) if js.error_code().0 == STREAM_NOT_FOUND)
}

pub(crate) fn create_stream(err: &CreateStreamError, name: &str) -> EventsError {
    match err.kind() {
        CreateStreamErrorKind::EmptyStreamName
        | CreateStreamErrorKind::InvalidStreamName
        | CreateStreamErrorKind::DomainAndExternalSet => {
            EventsError::config(format!("invalid stream configuration for {name:?}: {err}"))
        }
        CreateStreamErrorKind::JetStream(js) => jetstream(&js, "stream create/update"),
        CreateStreamErrorKind::TimedOut => {
            EventsError::unavailable("stream create/update: timed out")
        }
        CreateStreamErrorKind::JetStreamUnavailable
        | CreateStreamErrorKind::Response
        | CreateStreamErrorKind::NotFound
        | CreateStreamErrorKind::ResponseParse => {
            EventsError::unavailable(format!("stream create/update: {err}"))
        }
    }
}

pub(crate) fn consumer(err: &ConsumerError, durable: &str) -> EventsError {
    match err.kind() {
        ConsumerErrorKind::InvalidConsumerType | ConsumerErrorKind::InvalidName => {
            EventsError::config(format!(
                "invalid consumer configuration for {durable:?}: {err}"
            ))
        }
        ConsumerErrorKind::JetStream(js) => jetstream(&js, "consumer"),
        ConsumerErrorKind::TimedOut | ConsumerErrorKind::Request | ConsumerErrorKind::Other => {
            EventsError::unavailable(format!("consumer {durable:?}: {err}"))
        }
    }
}

/// A `JetStream` API error: 4xx with a stable error code is configuration, 5xx is availability.
pub(crate) fn jetstream(err: &async_nats::jetstream::Error, op: &str) -> EventsError {
    let code = err.error_code().0;
    if err.code() >= 500 || code == 10008 || code == 10023 || code == 10047 {
        EventsError::unavailable(format!("{op}: {err}"))
    } else {
        EventsError::config(format!("{op}: {err}"))
    }
}

/// Any other `async-nats` error (ack, flush, drain): the broker was not reachable.
pub(crate) fn transport(op: &str, err: &impl std::fmt::Display) -> EventsError {
    EventsError::unavailable(format!("{op}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::redact_urls;

    #[test]
    fn redacts_urls_and_embedded_credentials() {
        let text = r#"require_tls(true) asks for TLS, but "nats://alice:s3cret@localhost:4222" does not offer it"#;
        let out = redact_urls(text);
        assert_eq!(
            out,
            r#"require_tls(true) asks for TLS, but "<server>" does not offer it"#
        );
        assert!(!out.contains("s3cret"));
    }

    #[test]
    fn redacts_every_scheme_and_keeps_plain_text() {
        assert_eq!(
            redact_urls("tried tls://a:1, wss://b/x and ws://c"),
            "tried <server>, <server> and <server>"
        );
        assert_eq!(redact_urls("no server answered"), "no server answered");
        assert_eq!(redact_urls("odd :// marker"), "odd :// marker");
    }
}
