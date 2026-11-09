## Purpose
Safe CSV and a delivery port (spec 015, C6). `csv::cell(value)` defuses then quotes one cell: a value starting with `=`, `+`, `-`, `@`, tab or CR (`csv::FORMULA_LEADS`, OWASP) gets a leading `'`, and a value containing `,`, `"`, CR or LF is quoted with quotes doubled (`=1,2` gives `"'=1,2"`; FR-601). `csv::defuse(value)` is the first half alone; both return `Cow::Borrowed` when nothing changes. `csv::write(&columns, &rows)` writes the header and one line per row, every line (the last included) ending in CRLF, UTF-8 without BOM; `Column::new(header, fn(&R) -> String)` is one product-defined column and `ColumnSpec<R>` a list of them. `ExportSink<R>` (RPITIT: `name`, `deliver(&R) -> Result<()>`) is the CRM/webhook port; `Sinks::new(enabled).add(sink).dispatch(&record).await` calls each sink whose name `enabled(name)` allows (checked per call, so wire it to runtime flags) once, in order, and returns a `Delivery { sink, outcome: Delivered | Skipped | Failed(msg) }` per sink; a failing sink never fails the others or the call (FR-602). `Arc<S>` is a sink when `S` is.

## When not to use
- Do not call `Sinks::dispatch` inside a capture request; run it from a JetStream consumer of the domain events and `nak` with backoff on `Failed`.
- Do not use it to parse CSV; it only writes.
- Do not pre-escape or pre-defuse cell values; `write` does both, and doing it twice adds a second `'`.

## Features
- (default): `csv`, `Column`, `ExportSink`, `Sinks`, `Delivery`, `MemSink`, `FailingSink`. No IO; builds for wasm32.
- `ts`: ts-rs derives and `Bindings` (`packages/capture/src/generated/export`: `Delivery`, `DeliveryOutcome`).
- `wasm`: `wasm::csv_cell` (`csvCell(value)` in JS), bundled by `mbr-capture-wasm`.

## Environment
None.

## Wiring example
```rust
use mbr_export::{Column, Sinks, csv};

let columns = [
    Column::new("met_at", |l: &LeadRow| l.met_at.clone()),
    Column::new("name", |l: &LeadRow| l.name.clone()),
    Column::new("follow", |l: &LeadRow| l.tags.join(" ")),
    Column::new("done", |l: &LeadRow| if l.done { "yes".into() } else { String::new() }),
];
let body = csv::write(&columns, &rows);

let flags = flags.clone();
let sinks = Sinks::new(move |name| flags.enabled(&format!("export.{name}"))).add(hubspot);
for d in sinks.dispatch(&encounter).await {
    if !d.is_ok() { return Err(Nak::with_backoff(d.sink)); }
}
```

## Test adapter
`MemSink::new(name)` records deliveries (clones share them; `delivered()`); `FailingSink::new(name, message)` always fails and counts `calls()`. `fixtures/csv.json` holds the contracts/csv.md table shared by `tests/csv.rs` and `tests/wasm.rs`.
