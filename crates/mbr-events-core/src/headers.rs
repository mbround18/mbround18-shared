//! Transport-agnostic message headers and the header names every adapter sets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `JetStream` de-duplication key; always the envelope id.
pub const NATS_MSG_ID: &str = "Nats-Msg-Id";
/// Body media type; always [`APPLICATION_JSON`].
pub const CONTENT_TYPE: &str = "Content-Type";
/// The only shipped codec's media type.
pub const APPLICATION_JSON: &str = "application/json";
/// W3C trace context.
pub const TRACEPARENT: &str = "traceparent";
/// W3C trace state.
pub const TRACESTATE: &str = "tracestate";
/// `Event::VERSION` as decimal.
pub const MBR_SCHEMA_VERSION: &str = "Mbr-Schema-Version";
/// Envelope correlation id, when set.
pub const MBR_CORRELATION_ID: &str = "Mbr-Correlation-Id";
/// Dead-letter cause: `deserialize`, `panic`, `permanent`, `max_deliver` or `other`.
pub const MBR_ERROR: &str = "Mbr-Error";
/// First 512 bytes of the error `Display`; never the payload.
pub const MBR_ERROR_DETAIL: &str = "Mbr-Error-Detail";
/// Delivery attempt count at dead-letter time.
pub const MBR_ATTEMPTS: &str = "Mbr-Attempts";
/// Subject the dead-lettered message was consumed from.
pub const MBR_ORIGINAL_SUBJECT: &str = "Mbr-Original-Subject";
/// RFC 3339 dead-letter time from the injected clock.
pub const MBR_DEAD_LETTERED_AT: &str = "Mbr-Dead-Lettered-At";

/// Ordered multi-map of header name to values. Names are matched exactly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HeaderMap(BTreeMap<String, Vec<String>>);

impl HeaderMap {
    /// An empty map.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Replace every value of `name` with `value`.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.0.insert(name.into(), vec![value.into()]);
        self
    }

    /// Add `value` after any existing values of `name`.
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.0.entry(name.into()).or_default().push(value.into());
        self
    }

    /// Builder form of [`HeaderMap::insert`].
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.insert(name, value);
        self
    }

    /// First value of `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).and_then(|v| v.first()).map(String::as_str)
    }

    /// Every value of `name`, or an empty slice.
    #[must_use]
    pub fn get_all(&self, name: &str) -> &[String] {
        self.0.get(name).map_or(&[], Vec::as_slice)
    }

    /// Remove `name`, returning its values.
    pub fn remove(&mut self, name: &str) -> Option<Vec<String>> {
        self.0.remove(name)
    }

    /// `true` when `name` has at least one value.
    #[must_use]
    pub fn contains_key(&self, name: &str) -> bool {
        self.0.get(name).is_some_and(|v| !v.is_empty())
    }

    /// Copy every header of `other` over this map (replacing same-named values).
    pub fn extend(&mut self, other: &Self) {
        for (k, v) in &other.0 {
            self.0.insert(k.clone(), v.clone());
        }
    }

    /// `(name, value)` pairs in name order, one per value.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .flat_map(|(k, vs)| vs.iter().map(move |v| (k.as_str(), v.as_str())))
    }

    /// Number of distinct names.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// `true` when no header is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The underlying map.
    #[must_use]
    pub const fn as_map(&self) -> &BTreeMap<String, Vec<String>> {
        &self.0
    }
}

impl From<BTreeMap<String, Vec<String>>> for HeaderMap {
    fn from(m: BTreeMap<String, Vec<String>>) -> Self {
        Self(m)
    }
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for HeaderMap {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut m = Self::new();
        for (k, v) in iter {
            m.append(k, v);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_append_get() {
        let mut h = HeaderMap::new();
        h.insert(NATS_MSG_ID, "a").append("X", "1").append("X", "2");
        assert_eq!(h.get(NATS_MSG_ID), Some("a"));
        assert_eq!(h.get("X"), Some("1"));
        assert_eq!(h.get_all("X"), ["1", "2"]);
        assert_eq!(h.get_all("missing"), &[] as &[String]);
        assert!(h.contains_key("X"));
        assert_eq!(h.len(), 2);
        h.insert("X", "3");
        assert_eq!(h.get_all("X"), ["3"]);
        assert_eq!(h.iter().count(), 2);
        assert_eq!(h.remove("X"), Some(vec!["3".to_owned()]));
        assert!(!h.contains_key("X"));
    }

    #[test]
    fn serde_shape_is_name_to_list() {
        let h: HeaderMap = [("A", "1"), ("A", "2"), ("B", "x")].into_iter().collect();
        assert_eq!(
            serde_json::to_string(&h).unwrap(),
            r#"{"A":["1","2"],"B":["x"]}"#
        );
        let back: HeaderMap = serde_json::from_str(r#"{"A":["1","2"],"B":["x"]}"#).unwrap();
        assert_eq!(back, h);
    }
}
