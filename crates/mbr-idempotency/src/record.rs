//! [`StoredResponse`], [`Record`] and [`Claim`].

use std::time::SystemTime;

use bytes::Bytes;
use http::header::{CONTENT_TYPE, ETAG, LOCATION};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};

/// Response headers that are stored and replayed; every other header is dropped.
pub const REPLAYED_HEADERS: [HeaderName; 3] = [CONTENT_TYPE, LOCATION, ETAG];

/// A response as stored for replay: status, allow-listed headers and the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredResponse {
    /// HTTP status code.
    pub status: u16,
    /// Only `content-type`, `location` and `etag` ([`REPLAYED_HEADERS`]).
    pub headers: Vec<(HeaderName, HeaderValue)>,
    /// The whole body (never more than the layer's `max_body`).
    pub body: Bytes,
}

impl StoredResponse {
    /// Capture `status`, the allow-listed subset of `headers`, and `body`.
    #[must_use]
    pub fn capture(status: StatusCode, headers: &HeaderMap, body: Bytes) -> Self {
        let headers = REPLAYED_HEADERS
            .iter()
            .flat_map(|name| {
                headers
                    .get_all(name)
                    .iter()
                    .map(|v| (name.clone(), v.clone()))
            })
            .collect();
        Self {
            status: status.as_u16(),
            headers,
            body,
        }
    }
}

/// Whether a response with `status` is stored (2xx, and 4xx except 401, 403, 408, 409, 425 and
/// 429). Everything else is released so the retry runs the handler again.
#[must_use]
pub const fn is_storable(status: StatusCode) -> bool {
    let s = status.as_u16();
    matches!(s, 200..=299)
        || (matches!(s, 400..=499) && !matches!(s, 401 | 403 | 408 | 409 | 425 | 429))
}

/// The state of one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordState {
    /// A request holds the key until `leased_until`; after that the next claim reclaims it.
    InFlight {
        /// End of the lease.
        leased_until: SystemTime,
    },
    /// The first response, ready for replay.
    Done(StoredResponse),
}

/// One `(principal, key)` record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The request that owns the key.
    pub fingerprint: crate::Fingerprint,
    /// In flight or done.
    pub state: RecordState,
    /// After this instant the record is treated as absent and [`sweep`] deletes it.
    ///
    /// [`sweep`]: crate::IdempotencyStore::sweep
    pub expires_at: SystemTime,
}

impl Record {
    /// Whether a claim at `now` may take this record over (expired, or an abandoned lease).
    #[must_use]
    pub fn reclaimable(&self, now: SystemTime) -> bool {
        self.expires_at <= now
            || matches!(self.state, RecordState::InFlight { leased_until } if leased_until <= now)
    }
}

/// The result of one atomic [`claim`](crate::IdempotencyStore::claim).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    /// The caller now holds the key: run the handler, then `complete` or `release`.
    Fresh,
    /// The same request is still running under a valid lease.
    InFlight,
    /// The same request already finished: replay this.
    Replay(StoredResponse),
    /// The key belongs to a different request.
    Mismatch,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storable_statuses() {
        for s in [200, 201, 204, 299, 400, 404, 410, 422, 499] {
            assert!(
                is_storable(StatusCode::from_u16(s).unwrap_or_default()),
                "{s}"
            );
        }
        for s in [100, 301, 304, 401, 403, 408, 409, 425, 429, 500, 503] {
            assert!(
                !is_storable(StatusCode::from_u16(s).unwrap_or_default()),
                "{s}"
            );
        }
    }
}
