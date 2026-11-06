//! Regenerate the embedded release snapshot (`make feeds`).
//!
//! ```text
//! cargo run -p mbr-toolchain --example refresh-feeds --features fetch [-- DIR]
//! ```
//!
//! Writes one normalised `<stem>.json` per feed (pretty, trailing newline, lines newest
//! first) into `DIR`, default `crates/mbr-toolchain/feeds`. Sends `GITHUB_TOKEN` to the
//! GitHub API when set.
use std::{collections::BTreeSet, path::PathBuf, process::ExitCode};

use mbr_toolchain::{NetworkFeed, ReleaseFeed as _, Tool};

#[tokio::main]
async fn main() -> ExitCode {
    let dir = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("feeds"),
        PathBuf::from,
    );
    let feed = match NetworkFeed::new() {
        Ok(f) => f,
        Err(err) => {
            eprintln!("refresh-feeds: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut seen = BTreeSet::new();
    let mut failed = false;
    for tool in Tool::ALL {
        let stem = tool.feed().stem();
        if !seen.insert(stem) {
            continue;
        }
        let written = async {
            let releases = feed.releases(tool).await?;
            let path = dir.join(format!("{stem}.json"));
            std::fs::write(&path, releases.to_json().map_err(std::io::Error::other)?)?;
            Ok::<_, mbr_toolchain::Error>((path, releases.lines.len()))
        }
        .await;
        match written {
            Ok((path, n)) => println!("wrote {} ({n} lines)", path.display()),
            Err(err) => {
                eprintln!("refresh-feeds: {stem}: {err}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
