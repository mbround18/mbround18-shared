# mbr-capture-wasm

The WASM module behind [`@mbround18/capture`](../../packages/capture): the wasm-bindgen
exports of `mbr-codes`, `mbr-people`, `mbr-encounters`, `mbr-gatherings`, `mbr-annotations`
and `mbr-export` in one file.

## Why a separate crate

Each of those crates builds for wasm32 on its own, but six modules would mean six copies of
serde and the allocator and six fetches before the scan screen works. A cdylib that links all
six emits one module with every export. The crate has no code of its own; tests live with
the crates that own the exports.

Build it with `make capture-wasm`. The output goes to `packages/capture/wasm` (browser) and
`packages/capture/wasm-node` (vitest), both gitignored.
