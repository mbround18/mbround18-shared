//! Shared helpers for the suites.

use std::time::Duration;

use futures::StreamExt as _;
use futures::stream::BoxStream;
use mbr_events_core::{Event, Published};
use uuid::Uuid;

/// How long a suite waits for a delivery that must arrive.
pub const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);

/// Next item of `s`, or panic naming `case`.
pub async fn next_within<T>(case: &str, s: &mut BoxStream<'static, T>) -> T {
    let Ok(next) = tokio::time::timeout(DELIVERY_TIMEOUT, s.next()).await else {
        panic!("{case}: no delivery within {DELIVERY_TIMEOUT:?}");
    };
    next.unwrap_or_else(|| panic!("{case}: stream ended"))
}

/// Assert `s` yields nothing within `quiet`. With `Duration::ZERO` the stream is polled once.
pub async fn expect_quiet<T>(case: &str, s: &mut BoxStream<'static, T>, quiet: Duration) {
    let got = tokio::time::timeout(quiet, s.next()).await;
    assert!(
        !matches!(got, Ok(Some(_))),
        "{case}: unexpected delivery after quiet period"
    );
}

/// A durable name that is unique per run and valid for every adapter.
#[must_use]
pub fn unique_durable(case: &str) -> String {
    format!("{case}-{}", Uuid::new_v4().simple())
}

/// A subject token that is unique per run.
#[must_use]
pub fn unique_token() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Published messages whose envelope id is `id`.
#[must_use]
pub fn published_with_id(published: &[Published], id: Uuid) -> Vec<Published> {
    published
        .iter()
        .filter(|p| p.envelope.id == id)
        .cloned()
        .collect()
}

/// Decode `p` as `T`, panicking with `case` on failure.
pub fn decode_as<T: Event>(case: &str, p: &Published) -> mbr_events_core::Envelope<T> {
    p.decode::<T>()
        .unwrap_or_else(|e| panic!("{case}: published body does not decode: {e}"))
}
