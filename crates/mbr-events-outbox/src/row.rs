//! [`OutboxRow`]: the `sqlx::FromRow` mirror of `mbr_outbox`.

use std::fmt;

use chrono::{DateTime, Utc};
use mbr_events_core::HeaderMap;
use sqlx::types::Json;
use uuid::Uuid;

/// Derived state of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutboxState {
    /// Not yet published (or waiting for its next attempt).
    Pending,
    /// Published; `sent_at` is set.
    Sent,
    /// Gave up after `max_attempts`; `failed_at` is set.
    Failed,
}

impl OutboxState {
    /// Lowercase name for logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sent => "sent",
            Self::Failed => "failed",
        }
    }
}

/// One `mbr_outbox` row. `Debug` elides `payload`.
#[derive(Clone, sqlx::FromRow)]
pub struct OutboxRow {
    /// Envelope id (`Nats-Msg-Id`).
    pub id: Uuid,
    /// Publish subject.
    pub subject: String,
    /// Headers as they will be sent.
    pub headers: Json<HeaderMap>,
    /// Encoded envelope body.
    pub payload: Vec<u8>,
    /// Enqueue time.
    pub created_at: DateTime<Utc>,
    /// Earliest time the relay may (re)try.
    pub next_attempt_at: DateTime<Utc>,
    /// Publish attempts so far.
    pub attempts: i32,
    /// Set once published.
    pub sent_at: Option<DateTime<Utc>>,
    /// Set once given up.
    pub failed_at: Option<DateTime<Utc>>,
    /// Last publish error, truncated to 1024 characters; never contains the payload.
    pub last_error: Option<String>,
}

impl OutboxRow {
    /// Derived state.
    #[must_use]
    pub const fn state(&self) -> OutboxState {
        match (self.sent_at, self.failed_at) {
            (Some(_), _) => OutboxState::Sent,
            (None, Some(_)) => OutboxState::Failed,
            (None, None) => OutboxState::Pending,
        }
    }
}

impl fmt::Debug for OutboxRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboxRow")
            .field("id", &self.id)
            .field("subject", &self.subject)
            .field("state", &self.state())
            .field("attempts", &self.attempts)
            .field("created_at", &self.created_at)
            .field("next_attempt_at", &self.next_attempt_at)
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> OutboxRow {
        OutboxRow {
            id: Uuid::nil(),
            subject: "tests.ping".into(),
            headers: Json(HeaderMap::new()),
            payload: b"{\"secret\":\"hunter2\"}".to_vec(),
            created_at: DateTime::UNIX_EPOCH,
            next_attempt_at: DateTime::UNIX_EPOCH,
            attempts: 0,
            sent_at: None,
            failed_at: None,
            last_error: None,
        }
    }

    #[test]
    fn debug_elides_payload() {
        let text = format!("{:?}", row());
        assert!(!text.contains("hunter2"), "{text}");
        assert!(text.contains("payload_len: 20"), "{text}");
        assert!(text.contains("Pending"), "{text}");
    }

    #[test]
    fn state_is_derived() {
        let mut r = row();
        assert_eq!(r.state(), OutboxState::Pending);
        r.failed_at = Some(DateTime::UNIX_EPOCH);
        assert_eq!(r.state(), OutboxState::Failed);
        r.failed_at = None;
        r.sent_at = Some(DateTime::UNIX_EPOCH);
        assert_eq!(r.state(), OutboxState::Sent);
        assert_eq!(OutboxState::Sent.as_str(), "sent");
    }
}
