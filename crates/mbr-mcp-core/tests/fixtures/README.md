# Golden fixtures

Captured from the three ops servers so `mbr-mcp-core` and `mbr-mcp-testkit` can prove their
output matches what those servers ship. None of the sibling repositories was modified to
produce them.

| File | Source | Used by |
|---|---|---|
| `dockerops-tools.json` | `tools/list` of the installed `dockerops-mcp` | `schema_golden.rs`, `snapshots.rs` |
| `dockerops-tools.raw.json` | the same list before `compact()`, from a scratch copy (below) | `schema_golden.rs` |
| `fileops-tools.json` | `tools/list` of the installed `fileops-mcp` | `snapshots.rs` |
| `gitops-tools.json` | `tools/list` of the installed `gitops-mcp` | `snapshots.rs` |
| `initialize-dockerops.json` | `initialize` result of `dockerops-mcp` | shape reference for `initialize-minimal.json` |
| `initialize-minimal.json` | `initialize` result of this crate's `minimal-stdio` example | `minimal_stdio_e2e.rs` |
| `result-failed.json` | `dockerops-mcp` `compose {"verb":"down"}` (no `confirm`) | `result_golden.rs` |
| `result-with-structured.json` | `dockerops-mcp` `ps {}` with a `docker` stub that prints nothing | `result_golden.rs` |

## Provenance

- The siblings were at `dockerops` `0cd8a77`, `fileops` `a94fa44` and `gitops` `7edbcb5`. They
  have no release tags, so the fixtures are snapshots of the binaries installed from those
  heads (`~/.cargo/bin/*-mcp`, built against `rmcp` 3.5).
- rmcp 3.5 does not emit `resultType`. The goldens in `result_golden.rs` serialise with
  `result_type = None`, so they compare the same wire.

## Format

- Tool lists are canonical, the same bytes `mbr_mcp_testkit::snapshot_json` writes. That
  means pretty JSON with 2-space indents, object keys sorted recursively, tools sorted by
  `name`, and a trailing newline.
- `initialize-*.json` and `result-*.json` are the `result` object as compact JSON with the
  wire's key order, plus a trailing newline.

## Capturing

1. Run a short stdio session against each binary.
   - It sends `initialize` with `protocolVersion` `2025-06-18`, then
     `notifications/initialized`, then `tools/list`, and for dockerops the two `tools/call`s
     above.
   - It writes each raw response line to `<server>.<step>.line`.
   - Any client that does this works. `mbr_mcp_testkit::StdioClient` does it in-process. The
     original capture used a 40-line Python driver.
   - For dockerops, put a directory first on `PATH` whose `docker` is `#!/usr/bin/env bash` /
     `exit 0`. Then `ps` reports no containers and nothing reaches a real daemon.
2. Canonicalise.

   ```sh
   jq -S '.result.tools | sort_by(.name)' dockerops.tools.line > dockerops-tools.json
   jq -S '.result.tools | sort_by(.name)' fileops.tools.line   > fileops-tools.json
   jq -S '.result.tools | sort_by(.name)' gitops.tools.line    > gitops-tools.json
   jq -c '.result' dockerops.initialize.line   > initialize-dockerops.json
   jq -c '.result' dockerops.call_compose.line > result-failed.json
   jq -c '.result' dockerops.call_ps.line      > result-with-structured.json
   ```

3. `initialize-minimal.json` comes from the example, with the same session:

   ```sh
   cargo build -p mbr-mcp-core --example minimal-stdio
   # run the session against target/debug/examples/minimal-stdio, then:
   jq -c '.result' minimal.initialize.line > initialize-minimal.json
   ```

   Its keys, `capabilities` and `protocolVersion` were checked against
   `initialize-dockerops.json`. The test compares it with the version field masked, so a
   crate version bump does not break it.

### The raw (uncompacted) dockerops list

The contract calls for disabling `compact()` in dockerops temporarily. That would edit a
sibling, so the raw list was derived from a scratch crate outside both repositories instead.

- The scratch crate's `Cargo.toml` depends on
  `dockerops-cli = { path = "../dockerops/crates/dockerops-cli" }`,
  `rmcp = { version = "=3.5.1", features = ["server", "macros", "transport-io"] }`, `schemars`,
  `serde` and `serde_json`.
- Its `src/server.rs` is a verbatim copy of `dockerops/apps/dockerops-mcp/src/server.rs` with
  one block appended:

  ```rust
  impl DockerOpsServer {
      pub fn raw_router() -> ToolRouter<Self> { Self::tool_router() }
      pub fn compacted_router(&self) -> ToolRouter<Self> { self.tool_router.clone() }
  }
  ```

- Its `main` prints two `ListToolsResult::with_all_items(..)` lines: one for `raw_router()` and
  one for `compacted_router()`, each with `result_type = None`.
- The compacted line was checked byte-identical to the `result` of the live `tools/list` wire
  line. That proves the copy matches the shipped server. Then:

```sh
head -1 dockerops.lists | jq -S '.tools | sort_by(.name)' > dockerops-tools.raw.json
```

## Updating

- Snapshot assertions in downstream repositories rewrite their file when
  `MBR_UPDATE_SNAPSHOTS=1`.
- These fixtures are references to other repositories' output, so recapture them as above
  rather than regenerating them from this crate.
