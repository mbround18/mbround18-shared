# Quickstart validation: slam-usa Harvest Follow-ups

## Prerequisites

- Rust 1.99.1, Node ≥24 and pnpm (as in the repo).
- No network access is needed after the dependencies are fetched.

## 0. Dependency gate (before any code)

```bash
make deny            # with the typst =0.15.1 crates added; must pass with no new exceptions (SC-006)
```

## 1. mbr-typst (US1)

```bash
cargo test -p mbr-typst
```

Expected:
- `determinism`: 10 renders of `tests/fixtures/sample` give one distinct sha256 (SC-003).
- `sandbox`: `#import "@preview/x:0.1.0"`, `read("/etc/hostname")` and an unknown virtual path each fail with a typed error, and no system font is listed.
- `render`: page text contains the fixture title, PNG output has one image per page, `max_pages: Some(1)` on a 2-page fixture gives `TooManyPages`, and a broken template reports its file and line.
- `fonts`: every bundled face has an OFL entry.

## 2. SOPS check (US2)

```bash
pnpm --filter @mbround18/k8s-sops-check test
make k8s-check       # runs the check on templates/k8s, then render mode on the render (SC-007)
```

Expected:
- One test per rule. Each one fails on its fixture with exit 1 and passes on the clean tree with exit 0.
- Unknown flags exit with 2.
- The planted marker value never appears in stdout or stderr (SC-004).
- `make k8s-check` prints `k8s-sops-check: ok (...)`.

## 3. Telemetry (US3)

```bash
pnpm --filter @mbround18/web-telemetry test      # old tests unchanged + slam's ported tests
pnpm --filter @mbround18/web-telemetry check
```

Expected:
- The existing `index`, `browser` and `faro` tests are unchanged and pass.
- `scrub-vectors.json` passes in full.
- A record outside the definition, or in a category that was not granted, is never passed to the fake transport.
- `signal: "traces"` produces `resourceSpans`; the default produces `resourceLogs`.

## 4. SC-002: the existing user

Point shadow-run's `@mbround18/web-telemetry` dependency at this branch's commit. Its build and telemetry tests must pass with no code changes.

## 5. Provenance (FR-001)

```bash
grep -rniE 'slam|SLAM_' crates/mbr-typst packages/k8s-sops-check packages/web-telemetry docs/guides/{typst,k8s-sops-check,web-telemetry}.md
```

This must print nothing.
