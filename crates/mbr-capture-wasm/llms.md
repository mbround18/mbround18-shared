## Purpose
The one WASM module behind `@mbround18/capture` (spec 015, R9). A cdylib with no code of its own: it links `mbr-codes`, `mbr-people`, `mbr-encounters`, `mbr-gatherings`, `mbr-annotations` and `mbr-export`, each with its `wasm` feature, so their wasm-bindgen exports land in one module (`read`, `readWith`, `createPerson`, `fillPerson`, `encounterKey`, `validateEncounter`, `onNow`, `formatLocal`, `normaliseTags`, `csvCell`). `make capture-wasm` builds it with wasm-pack into `packages/capture/wasm` (browser) and `packages/capture/wasm-node` (vitest); both are gitignored.

## When not to use
- Do not depend on it from Rust; use the owning crate (`mbr_codes::read`, `mbr_encounters::key`, ...).
- Do not add exports here; put them in the crate that owns the logic, behind its `wasm` feature, and they appear in the bundle.
- Do not build one module per crate for the browser; each would carry its own serde and allocator.

## Features
None. The six crates are always built with `wasm`.

## Environment
None.

## Wiring example
```sh
make capture-wasm        # packages/capture/wasm{,-node}
make capture-wasm-test   # wasm-bindgen tests per crate, then the @mbround18/capture suite
```
```ts
import { encounterMutation, loadCapture } from "@mbround18/capture";

await loadCapture(); // optional warm-up; every call loads lazily
await outbox.enqueue(await encounterMutation({ tenant, context, raw, occurred_at: new Date().toISOString() }));
```

## Test adapter
None of its own. The exports are tested in their crates (`tests/wasm.rs` in mbr-codes, mbr-annotations and mbr-export) and through this module by `packages/capture/src/mutation.test.ts`, which skips with a warning when `make capture-wasm` has not run.
