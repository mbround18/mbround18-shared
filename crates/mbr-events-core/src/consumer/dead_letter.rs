//! Dead-letter envelopes: the original body republished on `<subject>.dead` with the
//! `Mbr-*` headers from `contracts/envelope.md`.

use std::time::SystemTime;

use crate::event::{RawEnvelope, format_rfc3339, millis};
use crate::headers::{
    HeaderMap, MBR_ATTEMPTS, MBR_DEAD_LETTERED_AT, MBR_ERROR, MBR_ERROR_DETAIL,
    MBR_ORIGINAL_SUBJECT, NATS_MSG_ID,
};
use crate::subject::dead_letter_subject;

/// Longest `Mbr-Error-Detail` value, in bytes.
pub const MAX_DETAIL_BYTES: usize = 512;

/// Build the dead-letter copy of `raw` after `attempts` deliveries.
///
/// The body is the original body, byte for byte: the dead-letter stream is a parking lot, not
/// a transformation. The returned headers carry the original transport headers plus `Mbr-Error`,
/// `Mbr-Error-Detail` (truncated to [`MAX_DETAIL_BYTES`], omitted when empty), `Mbr-Attempts`,
/// `Mbr-Original-Subject`, `Mbr-Dead-Lettered-At` and a `Nats-Msg-Id` of `<id>.dead.<attempts>`
/// so re-dead-lettering the same id after a redelivery is not deduplicated away.
#[must_use]
pub fn build(
    raw: &RawEnvelope,
    original_headers: &HeaderMap,
    error: &str,
    detail: &str,
    attempts: u32,
    now: SystemTime,
) -> (RawEnvelope, HeaderMap) {
    let dead = RawEnvelope {
        id: raw.id,
        subject: dead_letter_subject(&raw.subject),
        schema_version: raw.schema_version,
        correlation_id: raw.correlation_id.clone(),
        body: raw.body.clone(),
    };
    let mut headers = original_headers.clone();
    headers.remove(MBR_ERROR);
    headers.remove(MBR_ERROR_DETAIL);
    headers.insert(MBR_ERROR, error);
    let detail = truncate(detail);
    if !detail.is_empty() {
        headers.insert(MBR_ERROR_DETAIL, detail);
    }
    headers.insert(MBR_ATTEMPTS, attempts.to_string());
    headers.insert(MBR_ORIGINAL_SUBJECT, raw.subject.clone());
    headers.insert(MBR_DEAD_LETTERED_AT, format_rfc3339(millis(now)));
    headers.insert(NATS_MSG_ID, format!("{}.dead.{attempts}", raw.id));
    (dead, headers)
}

/// Cut `s` to at most [`MAX_DETAIL_BYTES`] on a char boundary, collapsing newlines so the value
/// stays a single header line.
fn truncate(s: &str) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    if one_line.len() <= MAX_DETAIL_BYTES {
        return one_line;
    }
    let mut end = MAX_DETAIL_BYTES;
    while !one_line.is_char_boundary(end) {
        end -= 1;
    }
    one_line[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bytes::Bytes;
    use uuid::Uuid;

    use super::*;
    use crate::headers::{MBR_CORRELATION_ID, TRACEPARENT};

    fn raw() -> RawEnvelope {
        RawEnvelope {
            id: Uuid::nil(),
            subject: "orders.placed".into(),
            schema_version: 2,
            correlation_id: Some("corr-1".into()),
            body: Bytes::from_static(b"{\"payload\":{}}"),
        }
    }

    #[test]
    fn dead_letter_matches_envelope_contract() {
        let mut original = HeaderMap::new();
        original.insert(TRACEPARENT, "00-abc-def-01");
        original.insert(MBR_CORRELATION_ID, "corr-1");
        original.insert(MBR_ERROR, "stale");
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let (dead, headers) = build(&raw(), &original, "permanent", "bad order", 3, now);

        assert_eq!(dead.subject, "orders.placed.dead");
        assert_eq!(dead.id, Uuid::nil());
        assert_eq!(dead.schema_version, 2);
        assert_eq!(dead.correlation_id.as_deref(), Some("corr-1"));
        assert_eq!(dead.body, raw().body, "body is the original, untouched");

        assert_eq!(headers.get(MBR_ERROR), Some("permanent"));
        assert_eq!(headers.get(MBR_ERROR_DETAIL), Some("bad order"));
        assert_eq!(headers.get(MBR_ATTEMPTS), Some("3"));
        assert_eq!(headers.get(MBR_ORIGINAL_SUBJECT), Some("orders.placed"));
        assert_eq!(
            headers.get(MBR_DEAD_LETTERED_AT),
            Some("2023-11-14T22:13:20.000Z")
        );
        assert_eq!(
            headers.get(NATS_MSG_ID),
            Some("00000000-0000-0000-0000-000000000000.dead.3")
        );
        assert_eq!(headers.get(TRACEPARENT), Some("00-abc-def-01"), "kept");
        assert_eq!(headers.get(MBR_CORRELATION_ID), Some("corr-1"), "kept");
        assert_eq!(headers.get_all(MBR_ERROR).len(), 1, "stale value replaced");
    }

    #[test]
    fn detail_is_truncated_single_line_and_omitted_when_empty() {
        let long = "é".repeat(400); // 800 bytes
        let (_, headers) = build(
            &raw(),
            &HeaderMap::new(),
            "panic",
            &long,
            1,
            SystemTime::UNIX_EPOCH,
        );
        let detail = headers.get(MBR_ERROR_DETAIL).unwrap();
        assert!(detail.len() <= MAX_DETAIL_BYTES);
        assert_eq!(
            detail.len(),
            MAX_DETAIL_BYTES,
            "cut on a char boundary at the limit"
        );
        assert!(detail.chars().all(|c| c == 'é'));

        let (_, headers) = build(
            &raw(),
            &HeaderMap::new(),
            "panic",
            "a\nb\r\nc",
            1,
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(headers.get(MBR_ERROR_DETAIL), Some("a b  c"));

        let (_, headers) = build(
            &raw(),
            &HeaderMap::new(),
            "permanent",
            "",
            1,
            SystemTime::UNIX_EPOCH,
        );
        assert!(!headers.contains_key(MBR_ERROR_DETAIL));
    }
}
