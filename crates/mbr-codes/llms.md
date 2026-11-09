## Purpose
Turn raw scanner text into a `Reading { id, name, organization, email, phone, url, format }` (spec 015, C1). `read(raw)` is pure and never fails: `Format::Sema2026` (`badge$code$first$last$company...`, at least 5 fields, all-digit badge, company rejoined with `$`), `Vcard` (`FN` over `N`, `ORG` `;` to spaces, first `EMAIL`/`TEL`/`URL`, parameters, groups, folding and escapes handled), `Mecard` (`N:last,first`, `ORG`, `EMAIL`, `TEL`, `URL`), `Url` (sets `url` only) and `Unknown` (empty; keep the raw value). Whitespace is collapsed and empty fields are `None`. `read_with(raw, &ReadPolicy { recognisers, decode })` runs a context's recognisers first, then `SNIFF_ORDER`; `decode: false` reads nothing. `reread(raws, &policy)` reads stored raw values again. `recognise::{sema2026, vcard, mecard, url}` are the single recognisers. `CodeResolver` (RPITIT port, `resolve(&CodeId) -> Option<Reading>`) looks a code up at its issuer; `MemResolver` is the map-backed adapter.

## When not to use
- Do not use it to decide who a person is; apply a reading to `mbr-people` with the provenance rule (machine values fill empty fields only).
- Do not decode codes from issuers that forbid it; give their context `ReadPolicy { decode: false, .. }`.
- Do not use it for image decoding; it reads the text a scanner already produced (the browser `BarcodeDetector` source lives in `@mbround18/capture`).

## Features
- (default): `read`, `read_with`, `reread`, recognisers, `CodeId`, `CodeResolver`, `MemResolver`. Builds for wasm32.
- `ts`: ts-rs derives and `Bindings` (`packages/capture/src/generated/codes`).
- `wasm`: `wasm::read` and `wasm::read_with` (`read`, `readWith` in JS), bundled by `mbr-capture-wasm`.
- `metrics`: `CodeMetrics::register(&registry)` with `code_reads_total{format}`.

## Environment
None.

## Wiring example
```rust
use mbr_codes::{CodeId, CodeResolver, Format, ReadPolicy, read_with};

let policy = ReadPolicy { recognisers: vec![Format::Sema2026], decode: true };
let reading = read_with(&raw, &policy);
metrics.observe(&reading);
if let Some(badge) = &reading.id {
    if let Some(more) = resolver.resolve(&CodeId::new("sema2026", badge)).await? {
        person.fill(&more, Source::Resolved("sema2026".into()), now)?;
    }
}
```

## Test adapter
`MemResolver::default().with(CodeId::new(issuer, id), reading)`. `fixtures/read.json` is the shared case table; `tests/wasm.rs` runs it through the wasm exports.
