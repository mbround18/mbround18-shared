## Purpose
Build-time kit that exports a service's shared Rust types to TypeScript and checks them against the committed GraphQL contract. It runs in the service's schema crate (like `example-contracts`), the crate holding the types shared with the frontend. `export_ts::<Bindings>(out_dir, &ExportConfig::new().required(&[..]).constant(NAME, value))` writes one ts-rs file per type, an `index.ts` barrel and a `constants.ts`, with 64-bit integers as `number`; it removes stale `*.ts` first and fails on a missing required type, two Rust types sharing one file, or any `bigint`. `canonical_sdl` / `sdl_hash_str` are 010's canonical SDL (the value of `CONTRACT_SDL_HASH` and `X-Contract-Hash`), shared byte for byte with `@mbround18/contracts`' `canonicalSdl`. `mk/bindings.mk` adds `make bindings`, `bindings-check` and `wasm-check`.

## When not to use
- Do not call it from server code; a server reaches it only through its schema crate's `graphql` feature. The server takes the hash from 010's `mbr_graphql_axum::build::sdl_hash` in `build.rs`.
- Do not use `#[ts(export)]` or `TS::export_all`: they write files during every `cargo test` and keep process-wide state; call `export_ts` from one test instead.
- Do not hand-edit `packages/contracts/src/generated*` or `src/contract-hash.ts`; run `make bindings`.
- Do not add `cdylib` to a schema crate unless its `wasm` feature is really built with wasm-bindgen; keep `crate-type = ["rlib"]` otherwise.

## Features
- `graphql`: `canonical_sdl`, `sdl_hash_str`, and re-exports of 010's `sdl_hash` (build scripts), `CanonicalSdl`, `ContractError`, `assert_sdl_matches` and `bless_or_assert`. No axum; builds for wasm32.
- `ts`: `export_ts`, `ExportConfig` (`new()`, `.required(&[..])`, `.constant(name, value)`), `Report { files, types }`. Errors: `Error::MissingRequired`, `FileCollision`, `BigIntEmitted`, `Ts`, `Io`.
- `wasm`: re-exports `Tsify` and `wasm_bindgen`, plus `json_serializer()` (`serde_wasm_bindgen::Serializer::json_compatible()`: maps as objects, no `BigInt`). Turns on `uuid/js` and `getrandom/wasm_js` on wasm32.

## Environment
None. `make bindings` reads `BINDINGS_CRATES` (default `example-contracts`), `WASM_CRATES` (default `mbr-contract-kit example-contracts`; `WASM_FEATURES_<crate>` adds `--features`), `CONTRACTS_PKG` (default `packages/contracts`), `CONTRACTS_NAME` and `BINDINGS_PATHS`, all Make variables.

## Wiring example
```toml
# schema crate: apps/<svc>/contracts/Cargo.toml
[features]
graphql = ["mbr-contract-kit/graphql", "dep:async-graphql"]
ts = ["mbr-contract-kit/ts", "dep:ts-rs"]
wasm = ["mbr-contract-kit/wasm", "dep:tsify", "dep:wasm-bindgen"]

[[test]]
name = "export_bindings"
required-features = ["ts"]
```

```rust
// types: #[cfg_attr(feature = "ts", derive(ts_rs::TS))] plus serde; then
#[cfg(feature = "ts")]
pub type Bindings = (Me, Note, PublicFlags);

// tests/export_bindings.rs
use mbr_contract_kit::{ExportConfig, export_ts};
let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packages/contracts/src/generated-ts");
let cfg = ExportConfig::new()
    .required(&["Me", "Note", "PublicFlags"])
    .constant("MAX_PAGE_SIZE", MAX_PAGE_SIZE);
export_ts::<Bindings>(&out, &cfg).unwrap();
```

```make
# root Makefile
include crates/mbr-contract-kit/mk/bindings.mk
check: ... bindings-check wasm-check
```

## Test adapter
`export_ts` takes any directory, so tests write to a `tempfile::tempdir()` and read the files back; it keeps no global state and can run many times per process. `tests/fixtures/contract-hash/*.graphql` with `.canonical.txt` and `.sha256` goldens are shared with the TypeScript `canonicalSdl` tests.
