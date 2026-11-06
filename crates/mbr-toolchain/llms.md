## Purpose
Toolchain support policy for project generators and doctors. `detect(tool, &impl CommandRunner)` runs the tool's version command (`rustc --version`, `kubectl version --client`, `kustomize version`, `kubeconform -v`, otherwise `--version`) with `NO_COLOR=1` and a 2 s `DETECT_TIMEOUT`, and returns `Detected { tool, present, version: Option<Version>, raw }`: a spawn failure or exit 127 is `present: false`, a timeout is present with `raw: "timed out"`, and the version is the first `v?N[.N[.N]]` token of stdout (stderr when stdout is empty). `detect_all(&[Tool], runner)` probes concurrently and keeps input order. `judge(&Detected, &Releases, Policy, today) -> Status` applies the policy and `resolve(&Detected, &Releases, ResolveOptions { prefer_lts, strict, rust_max_behind }, today) -> Result<Choice { version, source: System|Lts, warnings }>` picks a version: the system one unless `prefer_lts` and the system line is non-LTS or end of life (then the newest LTS, with `system node 25 does not satisfy the chosen LTS 26`), or the tool is missing (then the newest LTS with `node is not installed; targeting 26.13.0`, or `Err(Error::Missing)` without `prefer_lts`). `strict` turns a warning into `Err(Error::Strict)`. `doctor(tools, runner, feed, clock, rust_max_behind) -> Vec<Report>` combines them; `Report { tool, version, status, message, source }` serialises with `status` as the kebab kind (`end-of-life`). Every date decision reads `Clock::today()`.

| Tool | Policy | Warns when |
|---|---|---|
| node | `Lts` | the line is not LTS today, or is end of life (`Maintenance` after `active_until` is not a warning) |
| rustc, cargo | `LatestStable { max_behind: 3 }` | `max_behind` or more minors behind stable; endoflife.date EOL flags are ignored |
| pnpm | `LatestMajor` | a major behind the newest |
| docker, kubectl, psql, others | `Supported` | past the line's EOL date |
| any | — | `Missing` when required (rustc, cargo); `Unknown` and missing optional tools never warn |

## When not to use
- Do not use it to install or switch toolchains; it only reports and chooses a version string.
- Do not call the network adapters from a hot path or a test; the default build has no HTTP client at all.
- Do not treat `Status::Unknown` as a failure: no release data (offline, a line newer than the snapshot) is not a reason to block.

## Features
- default: everything above, plus the feeds `EmbeddedFeed` (snapshot compiled from `feeds/*.json`, `FeedSource::Embedded { date }`), `CachedFeed<F>` (`$XDG_CACHE_HOME/mbr/feeds/<stem>.json`, `DEFAULT_TTL` 24 h by mtime against the clock, atomic temp + rename, a corrupt entry is a miss with `warn!`, a stale entry answers when the inner feed fails, `FeedSource::Cache { age }`), `FallbackFeed::new(primary, fallback)` and `NoFeed`. All implement `ReleaseFeed::releases(tool) -> impl Future<Output = Result<Releases>> + Send`. The pure normalisers `feed::eol::normalize` and `feed::github::normalize` turn raw endoflife.date v1 and GitHub release-list JSON into `Releases`.
- `fetch`: `EndOfLifeFeed` (`https://endoflife.date/api/v1/products/<p>`), `GithubReleasesFeed` (`/repos/<o>/<r>/releases?per_page=30`, newest stable tag with the tool's prefix, e.g. `kustomize/`), and `NetworkFeed` dispatching by `Tool::feed()`. Requests send `User-Agent: mbr-toolchain/<version>` and nothing personal, time out after 10 s, and carry `GITHUB_TOKEN` as a bearer token when set (redacted in `Debug`, never logged). Adds reqwest (rustls).
- `testing`: `FixedClock::on(date)`.

## Environment
| Variable | Used by | Effect |
|---|---|---|
| `XDG_CACHE_HOME` (platform cache dir) | `CachedFeed::new` | cache location `<cache>/mbr/feeds` |
| `GITHUB_TOKEN` | `GithubReleasesFeed::new` (`fetch`) | raises the GitHub API rate limit |

## Wiring example
```rust
use mbr_mcp_runner::SystemRunner;
use mbr_toolchain::{CachedFeed, EmbeddedFeed, FallbackFeed, NoFeed, ResolveOptions, SystemClock, Tool, detect, doctor, resolve, Clock, ReleaseFeed};

// Offline: fresh cache, else the embedded snapshot.
let feed = FallbackFeed::new(CachedFeed::new(NoFeed)?, EmbeddedFeed);
// With `fetch`: FallbackFeed::new(CachedFeed::new(NetworkFeed::new()?)?, EmbeddedFeed)

let rows = doctor(&Tool::ALL, &SystemRunner, &feed, &SystemClock, 3).await;
let strict_failed = rows.iter().any(|r| r.is_warning());

let node = detect(Tool::Node, &SystemRunner).await;
let choice = resolve(&node, &feed.releases(Tool::Node).await?,
    ResolveOptions { prefer_lts: true, ..Default::default() }, SystemClock.today())?;
for w in &choice.warnings { eprintln!("warning: {w}"); }
```

## Test adapter
Pass `mbr_mcp_runner::ScriptedRunner` (feature `testing`) as the runner: `.ok(&["node", "--version"], "v26.13.0")`; an unscripted tool exits 127 and reads as missing. Use `EmbeddedFeed` or `feed::eol::normalize(product, fixture_bytes, date)` for release data, `FixedClock::on(date!(2026-11-06))` (feature `testing`) or your own `Clock` for today, and `CachedFeed::in_dir(inner, tempdir).clock(..)` for cache behaviour. The network adapters take `with_base_url(mock_server.uri())`.
