//! T011: embedded, cached and fallback feeds.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use common::{At, TODAY};
use mbr_toolchain::{
    CachedFeed, EmbeddedFeed, Error, FallbackFeed, FeedSource, NoFeed, ReleaseFeed, Releases,
    Result, Tool,
};
use time::OffsetDateTime;

#[tokio::test]
async fn embedded_covers_every_tool() {
    for tool in Tool::ALL {
        let r = EmbeddedFeed.releases(tool).await.unwrap();
        assert!(matches!(r.source, FeedSource::Embedded { .. }), "{tool}");
        assert!(!r.lines.is_empty(), "{tool}");
        assert_eq!(r.tool, tool.feed().stem());
    }
}

#[test]
fn embedded_lines_are_newest_first() {
    for tool in Tool::ALL {
        let r = EmbeddedFeed::get(tool).unwrap();
        let versions: Vec<_> = r.lines.iter().map(|l| l.version().unwrap()).collect();
        assert!(
            versions.windows(2).all(|w| w[0] > w[1]),
            "{tool}: {versions:?}"
        );
    }
}

/// Counts calls; answers from the embedded snapshot, or fails.
struct Counting {
    calls: AtomicUsize,
    fail: bool,
}

impl Counting {
    const fn new(fail: bool) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            fail,
        }
    }
}

impl ReleaseFeed for Counting {
    fn releases(&self, tool: Tool) -> impl std::future::Future<Output = Result<Releases>> + Send {
        self.calls.fetch_add(1, Ordering::SeqCst);
        std::future::ready(if self.fail {
            Err(Error::Feed {
                tool: "x".into(),
                reason: "down".into(),
            })
        } else {
            EmbeddedFeed::get(tool).map(|mut r| {
                r.source = FeedSource::Network;
                r
            })
        })
    }
}

fn hours_from_now(h: i64) -> Arc<At> {
    Arc::new(At(OffsetDateTime::now_utc() + time::Duration::hours(h)))
}

fn seed(dir: &std::path::Path) {
    let r = EmbeddedFeed::get(Tool::Node).unwrap();
    std::fs::write(dir.join("nodejs.json"), r.to_json().unwrap()).unwrap();
}

#[tokio::test]
async fn fresh_cache_skips_inner() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let inner = Counting::new(false);
    let feed = CachedFeed::in_dir(&inner, dir.path()).clock(hours_from_now(1));
    let r = feed.releases(Tool::Node).await.unwrap();
    assert!(
        matches!(r.source, FeedSource::Cache { age } if age >= Duration::from_mins(50)),
        "{:?}",
        r.source
    );
    assert_eq!(inner.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn stale_cache_refreshes_and_rewrites() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("nodejs.json"),
        "{\"tool\":\"nodejs\",\"fetched\":\"2020-01-01\",\"lines\":[]}",
    )
    .unwrap();
    let inner = Counting::new(false);
    let feed = CachedFeed::in_dir(&inner, dir.path()).clock(hours_from_now(25));
    let r = feed.releases(Tool::Node).await.unwrap();
    assert_eq!(r.source, FeedSource::Network);
    assert_eq!(inner.calls.load(Ordering::SeqCst), 1);
    let rewritten: Releases =
        serde_json::from_slice(&std::fs::read(dir.path().join("nodejs.json")).unwrap()).unwrap();
    assert_eq!(rewritten.fetched, TODAY);
    assert!(!dir.path().join("nodejs.json.tmp").exists());
}

#[tokio::test]
async fn corrupt_cache_is_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("nodejs.json"), "{not json").unwrap();
    let inner = Counting::new(false);
    let feed = CachedFeed::in_dir(&inner, dir.path()).clock(hours_from_now(0));
    assert_eq!(
        feed.releases(Tool::Node).await.unwrap().source,
        FeedSource::Network
    );
    assert_eq!(inner.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn stale_cache_answers_when_inner_fails() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path());
    let feed = CachedFeed::in_dir(Counting::new(true), dir.path()).clock(hours_from_now(48));
    let r = feed.releases(Tool::Node).await.unwrap();
    assert!(matches!(r.source, FeedSource::Cache { .. }));

    let empty = tempfile::tempdir().unwrap();
    let feed = CachedFeed::in_dir(NoFeed, empty.path());
    assert!(matches!(
        feed.releases(Tool::Node).await,
        Err(Error::Feed { .. })
    ));
}

#[tokio::test]
async fn fallback_reports_the_source_used() {
    let dir = tempfile::tempdir().unwrap();
    let chain = FallbackFeed::new(
        Counting::new(true),
        FallbackFeed::new(CachedFeed::in_dir(NoFeed, dir.path()), EmbeddedFeed),
    );
    let r = chain.releases(Tool::Sops).await.unwrap();
    assert!(
        matches!(r.source, FeedSource::Embedded { .. }),
        "{:?}",
        r.source
    );
    assert_eq!(r.source.to_string(), "embedded snapshot 2026-11-06");

    seed(dir.path());
    let r = chain.releases(Tool::Node).await.unwrap();
    assert!(
        matches!(r.source, FeedSource::Cache { .. }),
        "{:?}",
        r.source
    );

    let ok = FallbackFeed::new(Counting::new(false), EmbeddedFeed);
    assert_eq!(
        ok.releases(Tool::Node).await.unwrap().source,
        FeedSource::Network
    );
}
