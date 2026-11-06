# Contract: mbr-toolchain

## Messages (`Status` Display, matched by tests)

| Status | Text |
|---|---|
| `Supported` (LTS) | `ok (LTS, active until 2027-10-27)` |
| `Supported` (latest) | `ok (latest stable)` / `ok (supported until <date>)` / `ok (latest major)` |
| `Maintenance` | `ok (LTS maintenance until <date>)` (not a warning) |
| `NotLts` | `node 25 is not an LTS line; newest LTS is 26` |
| `Behind` | `rust 1.96 is 3 releases behind stable 1.99; Rust supports only the latest stable` |
| `EndOfLife` | `node 20 reached end of life on 2026-04-30` |
| `Unknown` | `unknown (<reason>)` |
| `Missing` (optional) | `missing (optional, used by make k8s-check); install: <hint>` |
| `Missing` (required) | `missing (required); install: <hint>` |

## Feed JSON (embedded `feeds/<tool>.json` and cache)

```json
{
  "tool": "nodejs",
  "fetched": "2026-11-06",
  "lines": [
    { "name": "26", "lts": true, "lts_from": "2026-10-28", "active_until": "2027-10-27",
      "eol": "2029-04-30", "latest": "26.13.0" }
  ]
}
```

Lines newest first. Missing dates are omitted. `make feeds` (feature `fetch`) regenerates every
file. The cache file adds nothing: its age is the file's mtime against the injected clock.

## Raw inputs (fixtures under `tests/fixtures/`)

- endoflife.date v1: `result.releases[]` with `name`, `isLts`, `ltsFrom`, `eoasFrom`, `isEol`,
  `eolFrom`, `latest.name`.
- GitHub: `GET /repos/<o>/<r>/releases/latest` → `tag_name` (with an optional prefix stripped,
  e.g. `kustomize/v5.7.1`). One line is synthesised: `{name: <major>, latest: <tag>}`.
