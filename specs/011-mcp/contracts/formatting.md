# Contract: formatting goldens (`mbr-mcp-core`)

Golden tests live in `crates/mbr-mcp-core/tests/{result_golden,text_golden,schema_golden}.rs` and
are written **before** the implementation. The values below are the contract; dockerops is the
reference wherever the two existing copies disagreed.

## Result helpers (`tests/result_golden.rs`)

Serialised with `serde_json::to_string(&CallToolResult)`.

| Call | JSON |
|---|---|
| `failed("no such container: web")` | `{"content":[{"type":"text","text":"no such container: web"}],"isError":true}` |
| `with_structured("2 containers".into(), &json!({"count":2}))` | `{"content":[{"type":"text","text":"2 containers"}],"structuredContent":{"count":2}}` |
| `respond::<Out, Error>(Ok(out))` where `out.text()="ok"`, `structured()=Some(json!({"a":1}))` | same shape as `with_structured("ok", {"a":1})` |
| `respond::<Out, Error>(Err(Error::InvalidRequest{detail:"bad"}))` | `Ok(failed("bad"))` → `{"content":[{"type":"text","text":"bad"}],"isError":true}` |

Key order and absence of `isError` on success follow rmcp's serialisation; the test pins that too.

## Text helpers (`tests/text_golden.rs`)

| Function | Input | Golden | Note |
|---|---|---|---|
| `human` | `0` | `0B` | |
| `human` | `812` | `812B` | |
| `human` | `1536` | `1.5K` | spec US2 scenario 5 |
| `human` | `9_600` | `9.3K` | fileops gave `9.4K` (rounding) — **changes** |
| `human` | `1024*1024` | `1M` | |
| `human` | `1_288_490_188` | `1.1G` | |
| `human` | `42*1024^3` | `42G` | |
| `compact_count` | `0` / `999` | `0` / `999` | |
| `compact_count` | `8_600` | `8.6k` | |
| `compact_count` | `12_400` | `12k` | fileops gave `12.4k` — **changes** |
| `compact_count` | `1_500_000` | `1500k` | fileops gave `1.5M` — **changes** |
| `plural` | `(1, "container")` | `1 container` | |
| `plural` | `(0, "container")` | `0 containers` | |
| `short_duration` | `9s` | `9s` | |
| `short_duration` | `182s` | `3m` | |
| `short_duration` | `5h` | `5h` | |
| `short_duration` | `9d` | `9d` | |
| `elide` | `("a\nb", 10)` | `a b` | newlines flattened |
| `elide` | `("abcdefghij", 5)` | `abcd…` | |
| `elide` | `("abcd", 4)` | `abcd` | |
| `parse_size` | `"0B"` | `Ok(0)` | |
| `parse_size` | `"41.2MB"` | `Ok(43_201_331)` | |
| `parse_size` | `"1.23GB"` | `Ok(1_320_702_443)` | |
| `parse_size` | `"N/A"` / `""` | `Err(ParseSize)` | dockerops returned `None` |

## Schema compaction (`tests/schema_golden.rs`)

- `compact_value(&mut raw)` where `raw = tests/fixtures/dockerops-tools.raw.json` (uncompacted `tools/list` captured by temporarily disabling `compact()` in dockerops at its current tag) must equal `tests/fixtures/dockerops-tools.json` (the shipped, compacted `tools/list`) byte-for-byte after `serde_json::to_string_pretty`.
- Unit cases on a hand-written schema: removes `$schema`; removes `default: null|false|[]`, keeps `default: 0|""|true|{}`; removes `format: "uint64"`, keeps `format: "int64"`; removes `minimum: 0`, keeps `minimum: 1`; `type: ["string","null"]` → `"string"`; `type: ["string","integer"]` unchanged; `description` and `title` untouched; recursion into `properties`, `items`, `anyOf`, `definitions`/`$defs`.

## Budget footer (`tests/budget.rs`)

| State | `footer()` |
|---|---|
| `skipped == 0` | `None` |
| `skipped == 1` | `Some("[1 skipped: raise max_bytes or narrow the request]")` |
| `skipped == 7` | `Some("[7 skipped: raise max_bytes or narrow the request]")` |

## Guard messages (`tests/guard.rs`)

| Call | `to_string()` |
|---|---|
| `ReadOnly(true).ensure_writable("compose down")` | `refused: compose down is not allowed in read-only mode` |
| `require_confirm(false, "prune", "deletes every unused image", DEFAULT_CONFIRM_HINT)` | `refused: prune deletes every unused image; pass confirm: true to proceed` |
| `require_confirm(true, ..)` / `ReadOnly(false).ensure_writable(..)` | `Ok(())` |
