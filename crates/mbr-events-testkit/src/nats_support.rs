//! `PublishedInspector` and `Redeliver` for `NatsBus` (feature `integration`).

use std::time::Duration;

use mbr_events_core::{Backoff, Published, RawEnvelope};
use mbr_events_nats::NatsBus;

use crate::events::STREAM;
use crate::publisher_suite::PublishedInspector;
use crate::subscriber_suite::Redeliver;

/// The `ack_wait` the NATS suites run with; redelivery waits for it to pass.
pub const NATS_ACK_WAIT: Duration = Duration::from_millis(500);

/// Reads the whole `MBR_TESTS` stream back as [`Published`] records.
///
/// Messages whose body is not an envelope are skipped: the publisher suite only looks up
/// messages by envelope id.
impl PublishedInspector for NatsBus {
    async fn published(&self) -> Vec<Published> {
        let Ok(mut stream) = self.jetstream().get_stream(STREAM).await else {
            return Vec::new();
        };
        let Ok(info) = stream.info().await else {
            return Vec::new();
        };
        let (first, last) = (info.state.first_sequence, info.state.last_sequence);
        let mut out = Vec::new();
        for seq in first..=last {
            let Ok(msg) = stream.get_raw_message(seq).await else {
                continue;
            };
            let Ok(mut envelope) = RawEnvelope::from_body(msg.payload) else {
                continue;
            };
            // The transport subject wins: a dead-letter carries the original body (and so the
            // original subject inside it) but was published on `<subject>.dead`.
            envelope.subject = msg.subject.to_string();
            let headers = mbr_events_nats::headers::from_nats(Some(&msg.headers));
            out.push(Published::new(envelope, headers));
        }
        out
    }
}

/// Redelivery on `JetStream` means waiting out `ack_wait`.
impl Redeliver for NatsBus {
    fn redeliver(&self) -> impl Future<Output = ()> + Send {
        tokio::time::sleep(NATS_ACK_WAIT + Duration::from_millis(250))
    }

    fn quiet(&self) -> Duration {
        Duration::from_millis(400)
    }

    fn ack_wait(&self) -> Duration {
        NATS_ACK_WAIT
    }

    /// Short nak delays so a scripted retry comes back within one [`Redeliver::redeliver`] wait.
    fn backoff(&self) -> Backoff {
        Backoff::new([
            Duration::from_millis(100),
            Duration::from_millis(200),
            Duration::from_millis(300),
        ])
        .unwrap_or_default()
    }
}
