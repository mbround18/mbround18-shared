//! `KvStore` contract rows.

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::future::Future;
use std::time::Duration;

use mbr_store_core::{Cursor, KvStore, Limit, StoreError};
use mbr_testkit::FakeClock;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

/// Bounds every row needs on the value type.
pub trait TestValue:
    Serialize + DeserializeOwned + PartialEq + Debug + Clone + Send + Sync
{
}
impl<V: Serialize + DeserializeOwned + PartialEq + Debug + Clone + Send + Sync> TestValue for V {}

fn value<V: TestValue>(n: u64) -> V {
    serde_json::from_value(json!({ "n": n })).expect("value type accepts {\"n\": u64}")
}

/// Run every row against fresh stores from `factory`.
pub async fn kv_suite<K, F, Fut>(factory: F)
where
    K: KvStore,
    K::Value: TestValue,
    F: Fn() -> Fut,
    Fut: Future<Output = (K, FakeClock)>,
{
    macro_rules! run {
        ($($case:ident),* $(,)?) => { $( { let (s, k) = factory().await; $case(&s, &k).await; } )* };
    }
    run!(
        put_get_roundtrip,
        missing_is_none,
        ttl_expiry,
        delete_reports_existence,
        list_prefix_paged_stable,
        invalid_cursor_rejected,
    );
}

/// `put` then `get` returns the key, value and no expiry.
pub async fn put_get_roundtrip<K: KvStore>(store: &K, _clock: &FakeClock)
where
    K::Value: TestValue,
{
    let v: K::Value = value(1);
    store.put("cfg/a", v.clone(), None).await.expect("put");
    let entry = store.get("cfg/a").await.expect("get").expect("present");
    assert_eq!(entry.key, "cfg/a");
    assert_eq!(entry.value, v);
    assert_eq!(entry.expires_at, None);
    let v2: K::Value = value(2);
    store
        .put("cfg/a", v2.clone(), None)
        .await
        .expect("overwrite");
    assert_eq!(
        store
            .get("cfg/a")
            .await
            .expect("get")
            .expect("present")
            .value,
        v2
    );
}

/// Unknown keys are `Ok(None)`.
pub async fn missing_is_none<K: KvStore>(store: &K, _clock: &FakeClock)
where
    K::Value: TestValue,
{
    assert!(store.get("nope").await.expect("get").is_none());
}

/// An entry with a TTL carries `expires_at` and vanishes once the clock passes it.
pub async fn ttl_expiry<K: KvStore>(store: &K, clock: &FakeClock)
where
    K::Value: TestValue,
{
    let ttl = Duration::from_secs(30);
    store
        .put("ttl/k", value::<K::Value>(1), Some(ttl))
        .await
        .expect("put");
    let entry = store.get("ttl/k").await.expect("get").expect("present");
    assert!(entry.expires_at.is_some(), "expires_at missing");
    clock.advance(ttl + Duration::from_secs(1));
    assert!(
        store.get("ttl/k").await.expect("get").is_none(),
        "entry outlived its ttl"
    );
    assert!(
        store
            .list_prefix("ttl/", Limit { value: 10 }, None)
            .await
            .expect("list")
            .items
            .is_empty(),
        "expired entry still listed"
    );
}

/// `delete` says whether a live entry existed.
pub async fn delete_reports_existence<K: KvStore>(store: &K, _clock: &FakeClock)
where
    K::Value: TestValue,
{
    store
        .put("d/k", value::<K::Value>(1), None)
        .await
        .expect("put");
    assert!(store.delete("d/k").await.expect("delete 1"));
    assert!(!store.delete("d/k").await.expect("delete 2"));
    assert!(!store.delete("d/never").await.expect("delete 3"));
}

/// 250 keys page in order by 100 with a keyset cursor; inserting during paging neither
/// duplicates nor skips keys that sort after the cursor.
pub async fn list_prefix_paged_stable<K: KvStore>(store: &K, _clock: &FakeClock)
where
    K::Value: TestValue,
{
    let mut expected = BTreeSet::new();
    for i in 0..250u64 {
        let key = format!("p/{i:04}");
        store
            .put(&key, value::<K::Value>(i), None)
            .await
            .expect("put");
        expected.insert(key);
    }
    store
        .put("q/other", value::<K::Value>(0), None)
        .await
        .expect("put other");

    let limit = Limit { value: 100 };
    let mut seen = Vec::new();
    let mut cursor: Option<Cursor> = None;
    let mut pages = 0;
    loop {
        let page = store
            .list_prefix("p/", limit, cursor.clone())
            .await
            .expect("list_prefix");
        pages += 1;
        assert!(page.items.len() <= 100);
        assert!(pages <= 10, "runaway paging");
        seen.extend(page.items.iter().map(|e| e.key.clone()));
        if pages == 1 {
            // Sorts after the cursor: must appear exactly once later.
            store
                .put("p/0150-late", value::<K::Value>(9), None)
                .await
                .expect("put late");
            expected.insert("p/0150-late".to_owned());
            // Sorts before the cursor: must not appear (and must not be duplicated).
            store
                .put("p/0000-early", value::<K::Value>(9), None)
                .await
                .expect("put early");
        }
        match page.next_cursor {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    assert!(pages >= 3, "expected at least 3 pages, got {pages}");
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!(seen, sorted, "keys not in order");
    let set: BTreeSet<_> = seen.iter().cloned().collect();
    assert_eq!(set.len(), seen.len(), "duplicate keys");
    assert_eq!(set, expected);
}

/// A cursor that is not ours is `InvalidCursor`.
pub async fn invalid_cursor_rejected<K: KvStore>(store: &K, _clock: &FakeClock)
where
    K::Value: TestValue,
{
    store
        .put("p/1", value::<K::Value>(1), None)
        .await
        .expect("put");
    for raw in ["!!!", "", "AQ", "eyJhIjoxfQ"] {
        let err = store
            .list_prefix("p/", Limit { value: 10 }, Some(Cursor::from_raw(raw)))
            .await
            .expect_err("bad cursor");
        assert!(matches!(err, StoreError::InvalidCursor), "{raw:?}: {err:?}");
    }
}
