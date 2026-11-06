//! Conformance suite for the `Publisher` port.

use mbr_events_core::headers::{CONTENT_TYPE, MBR_CORRELATION_ID, MBR_SCHEMA_VERSION, NATS_MSG_ID};
use mbr_events_core::{Envelope, Event as _, EventsError, Published, Publisher, RawEnvelope};
use mbr_testkit::FakeClock;

use crate::capture::tracing_capture;
use crate::events::{OrderPlaced, Ping, VersionedV2};
use crate::util::{decode_as, published_with_id};

/// How the suite reads back what an adapter published.
pub trait PublishedInspector: Send + Sync {
    /// Every message published so far, oldest first (or at least every message on `tests.>`).
    fn published(&self) -> impl Future<Output = Vec<Published>> + Send;

    /// Make every publish fail with `Unavailable` (`true`) or restore (`false`). Return `false`
    /// when the adapter cannot simulate this; the case is skipped.
    fn set_failing(&self, _failing: bool) -> bool {
        false
    }
}

/// Run every publisher case against `p`.
///
/// # Panics
/// With the failing case's name.
pub async fn publisher_suite<P: Publisher>(
    p: &P,
    clock: &FakeClock,
    inspect: &impl PublishedInspector,
) {
    publish_sets_msg_id_header(p, clock, inspect).await;
    publish_body_matches_envelope_contract(p, clock, inspect).await;
    duplicate_id_reports_duplicate_receipt(p, clock, inspect).await;
    invalid_subject_is_subject_error(p, clock).await;
    failing_bus_is_unavailable(p, clock, inspect).await;
    publish_emits_span_with_messaging_attributes(p, clock).await;
}

async fn publish_sets_msg_id_header<P: Publisher>(
    p: &P,
    clock: &FakeClock,
    inspect: &impl PublishedInspector,
) {
    const CASE: &str = "publish_sets_msg_id_header";
    let env = Envelope::new(clock, Ping { seq: 1 });
    let receipt = p
        .publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    assert_eq!(receipt.id, env.id, "{CASE}: receipt id");
    assert!(
        !receipt.duplicate,
        "{CASE}: first publish flagged duplicate"
    );
    let got = published_with_id(&inspect.published().await, env.id);
    assert_eq!(
        got.len(),
        1,
        "{CASE}: expected exactly one published message"
    );
    let h = &got[0].headers;
    assert_eq!(
        h.get(NATS_MSG_ID),
        Some(env.id.to_string().as_str()),
        "{CASE}: Nats-Msg-Id"
    );
    assert_eq!(
        h.get(CONTENT_TYPE),
        Some("application/json"),
        "{CASE}: Content-Type"
    );
    assert_eq!(
        h.get(MBR_SCHEMA_VERSION),
        Some("1"),
        "{CASE}: Mbr-Schema-Version"
    );
    assert_eq!(
        h.get(MBR_CORRELATION_ID),
        None,
        "{CASE}: no correlation header when unset"
    );
    assert_eq!(got[0].subject, Ping::SUBJECT, "{CASE}: subject");
}

async fn publish_body_matches_envelope_contract<P: Publisher>(
    p: &P,
    clock: &FakeClock,
    inspect: &impl PublishedInspector,
) {
    const CASE: &str = "publish_body_matches_envelope_contract";
    let env = Envelope::new(
        clock,
        OrderPlaced {
            order_id: "o-1".into(),
            total_cents: 1999,
        },
    )
    .with_correlation_id("req-7f3a");
    p.publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    let got = published_with_id(&inspect.published().await, env.id);
    assert_eq!(got.len(), 1, "{CASE}: expected one message");
    let v: serde_json::Value = serde_json::from_slice(&got[0].body)
        .unwrap_or_else(|e| panic!("{CASE}: body is not JSON: {e}"));
    assert_eq!(v["id"], env.id.to_string(), "{CASE}: id");
    assert_eq!(v["subject"], OrderPlaced::SUBJECT, "{CASE}: subject");
    assert_eq!(v["correlation_id"], "req-7f3a", "{CASE}: correlation_id");
    assert_eq!(v["schema_version"], 1, "{CASE}: schema_version");
    assert_eq!(
        v["payload"],
        serde_json::json!({"order_id": "o-1", "total_cents": 1999}),
        "{CASE}: payload"
    );
    assert!(
        v["occurred_at"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z') && s.len() == 24),
        "{CASE}: occurred_at is RFC 3339 with milliseconds and Z: {:?}",
        v["occurred_at"]
    );
    assert_eq!(
        got[0].headers.get(MBR_CORRELATION_ID),
        Some("req-7f3a"),
        "{CASE}: header"
    );
    assert_eq!(
        decode_as::<OrderPlaced>(CASE, &got[0]),
        env,
        "{CASE}: round trip"
    );

    let v2 = Envelope::new(clock, VersionedV2 { note: "v2".into() });
    p.publish(&v2)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    let got = published_with_id(&inspect.published().await, v2.id);
    assert_eq!(
        got[0].headers.get(MBR_SCHEMA_VERSION),
        Some("2"),
        "{CASE}: version 2 header"
    );
    assert_eq!(got[0].envelope.schema_version, 2, "{CASE}: version 2 body");
}

async fn duplicate_id_reports_duplicate_receipt<P: Publisher>(
    p: &P,
    clock: &FakeClock,
    inspect: &impl PublishedInspector,
) {
    const CASE: &str = "duplicate_id_reports_duplicate_receipt";
    let env = Envelope::new(clock, Ping { seq: 2 });
    let first = p
        .publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    let second = p
        .publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    assert!(!first.duplicate, "{CASE}: first flagged duplicate");
    assert!(
        second.duplicate,
        "{CASE}: second publish not flagged duplicate"
    );
    assert_eq!(second.id, env.id, "{CASE}: duplicate receipt id");
    let got = published_with_id(&inspect.published().await, env.id);
    assert_eq!(got.len(), 1, "{CASE}: duplicate was stored");
}

async fn invalid_subject_is_subject_error<P: Publisher>(p: &P, clock: &FakeClock) {
    const CASE: &str = "invalid_subject_is_subject_error";
    for bad in ["bad..subject", "has space", "tests.*", "tests.>", ""] {
        let env = Envelope::new(clock, Ping { seq: 3 }).with_subject(bad);
        match p.publish(&env).await {
            Err(EventsError::Subject(_)) => {}
            other => panic!("{CASE}: {bad:?} gave {other:?}"),
        }
    }
    // Raw path too.
    let raw =
        RawEnvelope::from_body(Envelope::new(clock, Ping { seq: 3 }).encode().unwrap()).unwrap();
    let raw = RawEnvelope {
        subject: "nope..x".into(),
        ..raw
    };
    let headers = raw.headers();
    match p.publish_raw(raw, headers).await {
        Err(EventsError::Subject(_)) => {}
        other => panic!("{CASE}: raw gave {other:?}"),
    }
}

async fn failing_bus_is_unavailable<P: Publisher>(
    p: &P,
    clock: &FakeClock,
    inspect: &impl PublishedInspector,
) {
    const CASE: &str = "failing_bus_is_unavailable";
    if !inspect.set_failing(true) {
        return;
    }
    let env = Envelope::new(clock, Ping { seq: 4 });
    let got = p.publish(&env).await;
    inspect.set_failing(false);
    match got {
        Err(e @ EventsError::Unavailable(_)) => assert!(e.is_retryable(), "{CASE}: retryable"),
        other => panic!("{CASE}: expected Unavailable, got {other:?}"),
    }
    assert!(
        published_with_id(&inspect.published().await, env.id).is_empty(),
        "{CASE}: failed publish was stored"
    );
    p.publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: publish after restore: {e}"));
}

async fn publish_emits_span_with_messaging_attributes<P: Publisher>(p: &P, clock: &FakeClock) {
    const CASE: &str = "publish_emits_span_with_messaging_attributes";
    let cap = tracing_capture();
    let env = Envelope::new(clock, Ping { seq: 5 });
    p.publish(&env)
        .await
        .unwrap_or_else(|e| panic!("{CASE}: {e}"));
    let span = cap
        .span("events.publish")
        .unwrap_or_else(|| panic!("{CASE}: no events.publish span; spans: {:?}", cap.spans()));
    assert!(
        span.field("messaging.system")
            .is_some_and(|s| !s.is_empty()),
        "{CASE}: messaging.system missing: {span:?}"
    );
    assert_eq!(
        span.field("messaging.operation.type"),
        Some("publish"),
        "{CASE}: {span:?}"
    );
    assert_eq!(
        span.field("messaging.destination.name"),
        Some(Ping::SUBJECT),
        "{CASE}: {span:?}"
    );
    assert_eq!(
        span.field("messaging.message.id"),
        Some(env.id.to_string().as_str()),
        "{CASE}: {span:?}"
    );
    assert!(
        span.field("messaging.message.body.size")
            .is_some_and(|s| s.parse::<u64>().is_ok_and(|n| n > 0)),
        "{CASE}: body size: {span:?}"
    );
    // Payloads never appear in telemetry.
    cap.assert_absent("\"seq\"");
}
