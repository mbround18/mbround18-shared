//! `async-nats` error families → [`EventsError`].
//!
//! Every mapping names the operation and the `async-nats` error kind. None includes a server
//! URL, a credential or a payload; `async-nats` error sources are kept as text because they
//! already omit those.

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

pub(crate) fn connect(err: &ConnectError, timeout: Duration) -> EventsError {
    match err.kind() {
        ConnectErrorKind::ServerParse => EventsError::config("invalid NATS server address"),
        ConnectErrorKind::Authentication | ConnectErrorKind::AuthorizationViolation => {
            EventsError::config("NATS authentication failed")
        }
        ConnectErrorKind::Tls => EventsError::config(format!("NATS TLS setup failed: {err}")),
        ConnectErrorKind::Configuration => {
            EventsError::config(format!("invalid NATS connect options: {err}"))
        }
        ConnectErrorKind::TimedOut => EventsError::Timeout(timeout),
        ConnectErrorKind::Dns | ConnectErrorKind::Io | ConnectErrorKind::MaxReconnects => {
            EventsError::unavailable(format!("nats connect: {err}"))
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
