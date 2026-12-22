# mbr-contract-kit

Build-time kit for a service's schema crate: export its Rust types to TypeScript, and check the
frontend's generated code against the committed GraphQL contract.

```toml
[dependencies]
mbr-contract-kit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.0" }
```

## What is in the box

| Feature | Gives you |
|---|---|
| `ts` | `export_ts::<Bindings>(dir, &cfg)`: one ts-rs file per type, an `index.ts` barrel and `constants.ts`; 64-bit integers become `number`; stale files are removed; a missing required type, a file-name clash or a `bigint` is an error |
| `graphql` | `canonical_sdl` / `sdl_hash_str`: the canonical SDL behind `CONTRACT_SDL_HASH`, identical to `canonicalSdl` in `@mbround18/contracts` |
| `wasm` | `Tsify`, `wasm_bindgen` and `json_serializer()` for crates also built with wasm-bindgen |

`mk/bindings.mk` adds three Make targets:

- `make bindings`: for each `BINDINGS_CRATES` crate run `cargo test -p <crate> --features ts`
  (its `export_bindings` test calls `export_ts`), then the contracts package's graphql-codegen
  and contract-hash scripts.
- `make bindings-check`: `bindings`, then fail if any generated file differs from the commit.
  A hand edit that was never committed is simply regenerated; a stale file in the commit fails.
- `make wasm-check`: every `WASM_CRATES` crate passes `cargo check --target
  wasm32-unknown-unknown --no-default-features`, plus `--features` from `WASM_FEATURES_<crate>`.

Set the variables before the `include` to point the targets at your crates:

| Variable | Default |
|---|---|
| `BINDINGS_CRATES` | `example-contracts` |
| `WASM_CRATES` | `mbr-contract-kit example-contracts` |
| `WASM_FEATURES_<crate>` | unset (for example `WASM_FEATURES_my-contracts := wasm`) |
| `CONTRACTS_PKG` / `CONTRACTS_NAME` | `packages/contracts` / `@mbround18/contracts` |
| `BINDINGS_PATHS` | `generated-ts/`, `generated/`, `contract-hash.ts` and `schema.graphql` under `CONTRACTS_PKG` |

The targets need cargo, pnpm, git and the `wasm32-unknown-unknown` target.

## A schema crate

```toml
[dependencies]
mbr-contract-kit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.0" }

[lib]
crate-type = ["rlib"]          # add "cdylib" only if the `wasm` feature is built with wasm-bindgen

[features]
graphql = ["mbr-contract-kit/graphql", "dep:async-graphql"]
ts = ["mbr-contract-kit/ts", "dep:ts-rs"]
wasm = ["mbr-contract-kit/wasm", "dep:tsify", "dep:wasm-bindgen"]

[[test]]
name = "export_bindings"
required-features = ["ts"]
```

```rust
// src/lib.rs: derive `ts_rs::TS` under the `ts` feature, then list the exported types
#[cfg(feature = "ts")]
pub type Bindings = (Me, Note, PublicFlags);
```

```rust
// tests/export_bindings.rs
use mbr_contract_kit::{ExportConfig, export_ts};

#[test]
fn export_bindings() {
    let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../packages/contracts/src/generated-ts");
    let cfg = ExportConfig::new()
        .required(&["Me", "Note", "PublicFlags"])
        .constant("MAX_PAGE_SIZE", example_contracts::MAX_PAGE_SIZE);
    export_ts::<example_contracts::Bindings>(&out, &cfg).unwrap();
}
```

In the root `Makefile`:

```make
WASM_CRATES := example-contracts
WASM_FEATURES_example-contracts := wasm
include crates/mbr-contract-kit/mk/bindings.mk

check: ... bindings-check wasm-check
```

Outside this repository, vendor `mk/bindings.mk` (for example as `mk/bindings.mk`) and include
that copy.

See `llms.md` for the full reference.
