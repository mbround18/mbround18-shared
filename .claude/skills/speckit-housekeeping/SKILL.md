---
name: "speckit-housekeeping"
description: "Clean house after implementation work: remove this repository's Docker test containers and prune stale target/ output and build cache. Runs automatically as the after_implement hook; also safe to run by hand between phases."
compatibility: "Requires the repository Makefile and scripts/clean-house.sh"
metadata:
  author: "mbround18-shared"
  source: ".specify/extensions.yml (after_implement)"
user-invocable: true
disable-model-invocation: false
---

## What this does

Run from the repository root:

```bash
make clean-house
```

That target runs `scripts/clean-house.sh`, then `make gc`.

- **Test containers.** It removes every container labelled `org.mbround18.shared=test`, with its anonymous volumes. All testkit helpers and integration tests in this workspace add that label.
- **Build output.** `gc` runs `cargo sweep` on `target/` and caps the Docker build cache.

## Rules

- **Never widen the filter.** Containers without the label belong to other projects or Compose stacks. Do not remove them, and do not prune named volumes.
- **Running tests win.** If a test binary from this checkout is still running, the script skips and says so. Re-run it once the tests finish. Pass `--force` only if the user asks.
- **Hygiene never fails work.** Every step exits 0. Report what was removed or skipped in one line, then continue with the completion report.
- **Preview when unsure.** `scripts/clean-house.sh --dry-run` lists what would go.
