# Quickstart: validating 013

Prerequisites: this repo built (`cargo build -p mbr`). Steps 1–5 use no network.

1. **Toolchain report (US3)**:
   `cargo run -p mbr -- doctor --offline`.
   - Expect one row per tool, with the source `embedded (2026-11-06)` or `cache (<age>)`.
   - Rust 1.99.1 should be `ok (latest stable)` and Node 26 `ok (LTS …)`.
   - Uninstalled tools (kustomize, kubeconform, …) show `missing (optional …)` with an install
     hint.
   - It should take under 3 s (SC-003). `--json` gives the same data as JSON.
2. **Dry run (US2)**:
   `cargo run -p mbr -- new roanoke --dir $TMP/roanoke --kind service --with postgres,nats,auth,web,k8s --dry-run --offline --mbr-source path=$PWD`.
   - Expect the file plan sorted by path. Nothing is written.
3. **Generate and build (SC-001)**:
   - Repeat step 2 without `--dry-run`, then `cd $TMP/roanoke && make check`. Expect it green
     with no edits.
   - `make test-integration` runs the same check for every kind (`apps/mbr/tests/generated.rs`).
4. **Sync (US4, SC-004)**:
   - In `$TMP/roanoke`, `mbr sync` should report `0 changes`.
   - Edit `Makefile`, then run `mbr sync --templates <a copy of crates/mbr-gen/templates with
     one Makefile change>`. Expect `conflict  Makefile`, and nothing written without `--take
     Makefile`.
5. **MCP (US1, US5)**:
   - Run `cargo test -p mbr-mcp-clap` (fixture CLI snapshot, calls, read-only, env barrier) and
     `cargo test -p mbr --test mcp` (the `mbr` binary over stdio; `tools/list` shows `new`,
     `add`, `sync`, `upgrade` and `doctor`).
   - `CLAUDE_CONFIG_PATH=$TMP/c.json cargo run -p mbr -- mcp install` should print `claude:
     added mbr`. A second run should print `unchanged`.
6. **Online refresh (optional, network)**:
   - `make feeds` rewrites `crates/mbr-toolchain/feeds/*.json`.
   - `git diff` should show only version and date movement.
