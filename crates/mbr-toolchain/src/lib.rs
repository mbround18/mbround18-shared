//! Toolchain policy for `mbr`: detect what is installed, compare it with release data, and
//! say whether it is still supported.
//!
//! The system version is preferred. LTS lines are favoured where a tool has them (Node), Rust
//! is judged by how many minor releases it is behind stable, and everything else by its
//! end-of-life date. Release data comes from a [`ReleaseFeed`]: the [`EmbeddedFeed`] snapshot
//! by default, a [`CachedFeed`], or the network adapters behind the `fetch` feature.
#![forbid(unsafe_code)]

mod clock;
mod detect;
mod error;
pub mod feed;
mod policy;
mod releases;
mod resolve;
mod status;
mod tool;
mod version;

use serde::{Serialize, Serializer};

#[cfg(any(test, feature = "testing"))]
pub use clock::FixedClock;
pub use clock::{Clock, SystemClock};
pub use detect::{DETECT_TIMEOUT, Detected, detect, detect_all};
pub use error::{Error, Result};
pub use feed::{CachedFeed, EmbeddedFeed, FallbackFeed, NoFeed, ReleaseFeed};
#[cfg(feature = "fetch")]
pub use feed::{EndOfLifeFeed, GithubReleasesFeed, NetworkFeed};
pub use policy::{Policy, judge};
pub use releases::{FeedSource, Line, Releases};
pub use resolve::{Choice, ChoiceSource, ResolveOptions, resolve};
pub use status::Status;
pub use tool::{FeedKey, Tool};
pub use version::{LineShape, Version};

/// One row of `mbr doctor`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The tool.
    pub tool: Tool,
    /// The detected version, if any.
    pub version: Option<Version>,
    /// The verdict; serialised as its kebab-case kind (`end-of-life`).
    #[serde(serialize_with = "status_kind")]
    pub status: Status,
    /// The verdict as text, per the contract wording.
    pub message: String,
    /// Where the release data came from (`network`, `cache, 3h old`, `embedded snapshot …`).
    pub source: Option<String>,
}

fn status_kind<S: Serializer>(status: &Status, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(status.kind())
}

impl Report {
    /// Whether `--strict` should fail on this row.
    #[must_use]
    pub const fn is_warning(&self) -> bool {
        self.status.is_warning()
    }
}

/// Detect `tools` concurrently and judge each against `feed`, as of `clock.today()`.
///
/// A feed failure yields `Unknown` for that tool rather than an error.
pub async fn doctor(
    tools: &[Tool],
    runner: &impl mbr_mcp_runner::CommandRunner,
    feed: &impl ReleaseFeed,
    clock: &dyn Clock,
    rust_max_behind: u32,
) -> Vec<Report> {
    let today = clock.today();
    let detected = detect_all(tools, runner).await;
    let mut reports = Vec::with_capacity(detected.len());
    for d in detected {
        let (status, source) = if d.present {
            match feed.releases(d.tool).await {
                Ok(releases) => (
                    judge(
                        &d,
                        &releases,
                        Policy::for_tool(d.tool, rust_max_behind),
                        today,
                    ),
                    Some(releases.source.to_string()),
                ),
                Err(err) => (
                    Status::Unknown {
                        reason: format!("release data unavailable: {err}"),
                    },
                    None,
                ),
            }
        } else {
            (Status::Missing { tool: d.tool }, None)
        };
        reports.push(Report {
            tool: d.tool,
            version: d.version,
            message: status.to_string(),
            status,
            source,
        });
    }
    reports
}
