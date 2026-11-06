//! Durable pull consumers: get-or-create, fetch loop, `JetStream`-backed acks.

use std::time::Duration;

use async_nats::jetstream::consumer::{AckPolicy, Consumer, DeliverPolicy, pull};
use async_nats::jetstream::{AckKind, Context, Message};
use futures::StreamExt as _;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use mbr_events_core::headers::{MBR_CORRELATION_ID, MBR_SCHEMA_VERSION, NATS_MSG_ID};
use mbr_events_core::{
    AckHandle, Acker, EventsError, RawDelivery, RawEnvelope, Result, SubscribeSpec,
};
use tracing::{debug, warn};
use uuid::Uuid;

use crate::error;
use crate::headers::from_nats;

/// Pause after a fetch error before retrying, so a dead broker does not spin the loop.
const FETCH_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Build the pull consumer config for `spec`.
#[must_use]
pub(crate) fn consumer_config(spec: &SubscribeSpec) -> pull::Config {
    let mut cfg = pull::Config {
        durable_name: Some(spec.durable.clone()),
        name: Some(spec.durable.clone()),
        deliver_policy: if spec.replay_from_start {
            DeliverPolicy::All
        } else {
            DeliverPolicy::New
        },
        ack_policy: AckPolicy::Explicit,
        ack_wait: spec.ack_wait,
        max_deliver: i64::from(spec.max_deliver),
        ..pull::Config::default()
    };
    match spec.filter_subjects.as_slice() {
        [] => {}
        [one] => cfg.filter_subject.clone_from(one),
        many => cfg.filter_subjects = many.to_vec(),
    }
    cfg
}

/// Open the durable consumer and return a stream of raw deliveries.
///
/// The returned stream fetches batches of `spec.batch_size` with `spec.expires`, recreates the
/// consumer when the server reports it (or its stream) missing, and ends when the `JetStream`
/// context is dropped by the caller dropping the stream.
pub(crate) async fn subscribe(
    js: Context,
    spec: SubscribeSpec,
) -> Result<BoxStream<'static, RawDelivery>> {
    spec.validate()?;
    let consumer = open_consumer(&js, &spec).await?;
    let state = LoopState { js, spec, consumer };
    Ok(futures::stream::unfold(state, fetch_next).flatten().boxed())
}

struct LoopState {
    js: Context,
    spec: SubscribeSpec,
    consumer: Consumer<pull::Config>,
}

async fn open_consumer(js: &Context, spec: &SubscribeSpec) -> Result<Consumer<pull::Config>> {
    let stream = js
        .get_stream(&spec.stream)
        .await
        .map_err(|e| error::get_stream(&e, &spec.stream))?;
    stream
        .get_or_create_consumer(&spec.durable, consumer_config(spec))
        .await
        .map_err(|e| error::consumer(&e, &spec.durable))
}

/// One fetch round: yields a stream of this batch's deliveries plus the state for the next.
async fn fetch_next(mut st: LoopState) -> Option<(BoxStream<'static, RawDelivery>, LoopState)> {
    let batch = st
        .consumer
        .fetch()
        .max_messages(st.spec.batch_size as usize)
        .expires(st.spec.expires)
        .messages()
        .await;
    let batch = match batch {
        Ok(b) => b,
        Err(e) => {
            warn!(durable = %st.spec.durable, error = %e, "jetstream fetch failed; retrying");
            tokio::time::sleep(FETCH_RETRY_DELAY).await;
            if let Ok(c) = open_consumer(&st.js, &st.spec).await {
                st.consumer = c;
            }
            return Some((futures::stream::empty().boxed(), st));
        }
    };
    let durable = st.spec.durable.clone();
    let deliveries = batch
        .filter_map(move |item| {
            let durable = durable.clone();
            async move {
                match item {
                    Ok(msg) => Some(to_delivery(msg)),
                    Err(e) => {
                        debug!(durable = %durable, error = %e, "jetstream batch item error");
                        None
                    }
                }
            }
        })
        .boxed();
    Some((deliveries, st))
}

/// Convert a `JetStream` message into a [`RawDelivery`]. Bodies that are not envelopes get a
/// lenient envelope rebuilt from headers so the handler layer can dead-letter them.
fn to_delivery(msg: Message) -> RawDelivery {
    let (attempt, stream_sequence, consumer_sequence, pending) =
        msg.info().map_or((1, None, None, None), |i| {
            (
                u32::try_from(i.delivered).unwrap_or(u32::MAX).max(1),
                Some(i.stream_sequence),
                Some(i.consumer_sequence),
                Some(i.pending),
            )
        });
    let (inner, acker) = msg.split();
    let headers = from_nats(inner.headers.as_ref());
    let raw = RawEnvelope::from_body(inner.payload.clone()).unwrap_or_else(|_| RawEnvelope {
        id: headers
            .get(NATS_MSG_ID)
            .and_then(|s| Uuid::parse_str(s).ok())
            .unwrap_or(Uuid::nil()),
        subject: inner.subject.to_string(),
        schema_version: headers
            .get(MBR_SCHEMA_VERSION)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        correlation_id: headers.get(MBR_CORRELATION_ID).map(ToOwned::to_owned),
        body: inner.payload,
    });
    RawDelivery {
        raw,
        attempt,
        stream_sequence,
        consumer_sequence,
        pending,
        headers,
        ack: AckHandle::new(JsAcker(acker)),
    }
}

/// [`Acker`] over a `JetStream` message's ack reply.
struct JsAcker(async_nats::jetstream::message::Acker);

impl JsAcker {
    fn send(&self, kind: AckKind) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.0
                .ack_with(kind)
                .await
                .map_err(|e| EventsError::unavailable(format!("jetstream ack failed: {e}")))
        })
    }
}

impl Acker for JsAcker {
    fn ack(&self) -> BoxFuture<'_, Result<()>> {
        self.send(AckKind::Ack)
    }

    fn nak(&self, delay: Option<Duration>) -> BoxFuture<'_, Result<()>> {
        self.send(AckKind::Nak(delay))
    }

    fn term(&self, _reason: String) -> BoxFuture<'_, Result<()>> {
        self.send(AckKind::Term)
    }

    fn progress(&self) -> BoxFuture<'_, Result<()>> {
        self.send(AckKind::Progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_from_spec() {
        let spec = SubscribeSpec::new("ORDERS", "billing")
            .filter("orders.created")
            .max_deliver(3)
            .ack_wait(Duration::from_secs(7));
        let cfg = consumer_config(&spec);
        assert_eq!(cfg.durable_name.as_deref(), Some("billing"));
        assert_eq!(cfg.filter_subject, "orders.created");
        assert_eq!(cfg.filter_subjects, Vec::<String>::new());
        assert_eq!(cfg.max_deliver, 3);
        assert_eq!(cfg.ack_wait, Duration::from_secs(7));
        assert_eq!(cfg.deliver_policy, DeliverPolicy::New);
        assert_eq!(cfg.ack_policy, AckPolicy::Explicit);

        let spec = SubscribeSpec::new("ORDERS", "billing")
            .filter("a")
            .filter("b")
            .replay_from_start(true);
        let cfg = consumer_config(&spec);
        assert_eq!(cfg.filter_subject, "");
        assert_eq!(cfg.filter_subjects, ["a", "b"]);
        assert_eq!(cfg.deliver_policy, DeliverPolicy::All);
    }
}
