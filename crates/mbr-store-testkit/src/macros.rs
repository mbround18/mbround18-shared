//! The `*_conformance!` macros.

/// Prefix `$item` with `#[ignore]` when the flag group is `{ ignore }`.
#[macro_export]
#[doc(hidden)]
macro_rules! __maybe_ignore {
    ({} $item:item) => {
        $item
    };
    ({ ignore } $item:item) => {
        #[ignore = "needs Docker; run via `make test-integration`"]
        $item
    };
    ({ $other:ident } $item:item) => {
        compile_error!(concat!(
            "unknown conformance flag `",
            stringify!($other),
            "`; expected `ignore`"
        ));
    };
}

/// One `#[tokio::test]` per [`BlobStore`](mbr_blob_core::BlobStore) contract row.
///
/// Expands to a module named `blob_store_conformance`. The factory is a closure returning a
/// future of a fresh, empty store (or `Result` of one). Append `, ignore` to mark every test
/// `#[ignore]`.
///
/// ```ignore
/// mbr_store_testkit::blob_store_conformance!(|| async { MemoryBlobStore::new() });
/// ```
#[macro_export]
macro_rules! blob_store_conformance {
    ($factory:expr $(, $flag:ident)?) => {
        mod blob_store_conformance {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__blob_store_tests! { $factory; { $($flag)? };
                put_get_roundtrip, put_overwrites, put_if_none_match_rejects_existing, get_missing_is_none, head_matches_put_meta, get_range_clamps, delete_is_idempotent, list_prefix_ordered_and_paged, list_empty_prefix, copy_overwrites_and_missing_is_not_found, delete_prefix_counts, stream_body_unknown_size, etag_changes_on_content_change, invalid_keys_rejected_before_io, health_is_up
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __blob_store_tests {
    ($factory:expr; $flag:tt; $($test:ident),* $(,)?) => { $(
        $crate::__maybe_ignore! { $flag
            #[::tokio::test]
            async fn $test() {
                let store = $crate::__ready!(($factory)().await);
                $crate::conformance::blob::$test(&store).await;
            }
        }
    )* };
}

/// One `#[tokio::test]` per [`Presign`](mbr_blob_core::Presign) contract row.
///
/// Expands to a module named `presign_conformance`. Same factory shape as
/// [`blob_store_conformance!`].
#[macro_export]
macro_rules! presign_conformance {
    ($factory:expr $(, $flag:ident)?) => {
        mod presign_conformance {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__presign_tests! { $factory; { $($flag)? };
                presign_get_url_has_expiry, presign_put_then_head, error_does_not_leak_signature
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __presign_tests {
    ($factory:expr; $flag:tt; $($test:ident),* $(,)?) => { $(
        $crate::__maybe_ignore! { $flag
            #[::tokio::test]
            async fn $test() {
                let store = $crate::__ready!(($factory)().await);
                $crate::conformance::presign::$test(&store).await;
            }
        }
    )* };
}

/// One `#[tokio::test]` per [`Cache`](mbr_cache_redis::Cache) contract row.
///
/// Expands to a module named `cache_conformance`. The factory returns `(cache, FakeClock)`; the
/// clock must be the one the adapter reads. Adapters on real time, like Redis, may hand back an
/// unused clock: the TTL rows then fall back to one real wait of about a second.
#[macro_export]
macro_rules! cache_conformance {
    ($factory:expr $(, $flag:ident)?) => {
        mod cache_conformance {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__cache_tests! { $factory; { $($flag)? };
                set_get_roundtrip, miss_is_none, ttl_expires_with_clock, delete_reports_existence, get_or_compute_runs_once_under_contention, get_or_compute_propagates_error_and_releases_lock, try_lock_is_exclusive, lock_release_is_compare_and_delete, queue_fifo_and_timeout, poisoned_value_is_serde_error_and_deleted, invalid_keys_rejected
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __cache_tests {
    ($factory:expr; $flag:tt; $($test:ident),* $(,)?) => { $(
        $crate::__maybe_ignore! { $flag
            #[::tokio::test]
            async fn $test() {
                let (cache, clock) = $crate::__ready!(($factory)().await);
                $crate::conformance::cache::$test(&cache, &clock).await;
            }
        }
    )* };
}

/// One `#[tokio::test]` per [`KvStore`](mbr_store_core::KvStore) contract row.
///
/// Expands to a module named `kv_conformance`. The factory returns `(store, FakeClock)`.
#[macro_export]
macro_rules! kv_conformance {
    ($factory:expr $(, $flag:ident)?) => {
        mod kv_conformance {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__kv_tests! { $factory; { $($flag)? };
                put_get_roundtrip, missing_is_none, ttl_expiry, delete_reports_existence, list_prefix_paged_stable, invalid_cursor_rejected
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __kv_tests {
    ($factory:expr; $flag:tt; $($test:ident),* $(,)?) => { $(
        $crate::__maybe_ignore! { $flag
            #[::tokio::test]
            async fn $test() {
                let (store, clock) = $crate::__ready!(($factory)().await);
                $crate::conformance::kv::$test(&store, &clock).await;
            }
        }
    )* };
}

/// One `#[tokio::test]` per [`JobQueue`](mbr_store_core::JobQueue) contract row.
///
/// Expands to a module named `job_queue_conformance`. The factory returns `(queue, FakeClock)`.
#[macro_export]
macro_rules! job_queue_conformance {
    ($factory:expr $(, $flag:ident)?) => {
        mod job_queue_conformance {
            #![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]
            use super::*;
            $crate::__job_queue_tests! { $factory; { $($flag)? };
                enqueue_claim_complete, claim_respects_available_at, lease_expiry_makes_job_claimable_again, fail_applies_backoff_and_increments_attempts, claim_filters_by_kind, concurrent_claimers_never_share_a_job, complete_unknown_is_not_found
            }
        }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! __job_queue_tests {
    ($factory:expr; $flag:tt; $($test:ident),* $(,)?) => { $(
        $crate::__maybe_ignore! { $flag
            #[::tokio::test]
            async fn $test() {
                let (queue, clock) = $crate::__ready!(($factory)().await);
                $crate::conformance::jobs::$test(&queue, &clock).await;
            }
        }
    )* };
}
