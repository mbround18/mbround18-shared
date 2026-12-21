//! SC-005: no key, digest or value reaches spans or logs (036 T019).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use mbr_auth_testkit::capture_spans;
use mbr_cache_local::{LocalCache, MemInvalidations, Salt, attach};

const KEY: &str = "token-hash-7f3a9c";
const VALUE: &str = "grant-for-lore-write-51c2";

#[tokio::test(flavor = "current_thread")]
async fn keys_and_values_never_reach_telemetry() {
    let spans = capture_spans();
    let bus = MemInvalidations::bus();
    let cache = LocalCache::<str, String>::builder("no_keys")
        .ttl(Duration::from_secs(5))
        .max_entries(10)
        .salt(Salt::from_bytes([5; 32]))
        .build()
        .unwrap();
    let _h = attach(&cache, bus.clone()).await.unwrap();

    cache
        .get_or_load(KEY, || async { Ok::<_, ()>(VALUE.to_owned()) })
        .await
        .unwrap();
    cache.forget(KEY).await.unwrap();
    bus.inject("no_keys", "garbage");
    bus.gap();
    tokio::time::sleep(Duration::from_millis(20)).await;

    assert!(
        !spans.spans_named("cache.announce").is_empty(),
        "announces are traced"
    );
    for secret in [KEY, VALUE] {
        spans.assert_absent(secret);
    }
    // The digest travels on the wire, never in telemetry: no 32-hex-digit string appears.
    for record in spans.all() {
        for value in record.fields.values() {
            assert!(
                !value
                    .split(|c: char| !c.is_ascii_hexdigit())
                    .any(|w| w.len() >= 32),
                "{record:?}"
            );
        }
    }
}
