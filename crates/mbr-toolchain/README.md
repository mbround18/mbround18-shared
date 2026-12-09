# mbr-toolchain

Is the toolchain on this machine still supported? `mbr-toolchain` runs each tool's version
command, compares the answer with release data, and says so in one line: `ok (LTS, active
until 2027-10-27)`, `node 25 is not an LTS line; newest LTS is 26`, `rust 1.96 is 3 releases
behind stable 1.99; Rust supports only the latest stable`.

```toml
[dependencies]
mbr-toolchain = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.3.0" }
```

## What is in the box

- `detect` / `detect_all`: probe `rustc`, `cargo`, `node`, `pnpm`, `docker`, `kubectl`,
  `kustomize`, `kubeconform`, `sops`, `psql` and `nats` through the `mbr-mcp-runner` port, 2 s
  each, concurrently.
- `judge`: the policy. Node must be on an LTS line, Rust within N minor releases of stable
  (default 3), pnpm on the latest major, everything else before its end-of-life date.
- `resolve`: prefer the system version; with `prefer_lts`, target the newest LTS instead of
  a non-LTS or end-of-life system version, and say why.
- `doctor`: all of the above as `Report` rows (`Serialize`), the data behind `mbr doctor`.
- Release data offline by default: an embedded snapshot plus a 24 h file cache. The `fetch`
  feature adds endoflife.date and GitHub adapters.

```rust,no_run
use mbr_mcp_runner::SystemRunner;
use mbr_toolchain::{EmbeddedFeed, SystemClock, Tool, doctor};

# async fn run() {
for row in doctor(&Tool::ALL, &SystemRunner, &EmbeddedFeed, &SystemClock, 3).await {
    println!("{:<12} {}", row.tool, row.message);
}
# }
```

Refresh the embedded snapshot with `make feeds`. See [`llms.md`](llms.md).
