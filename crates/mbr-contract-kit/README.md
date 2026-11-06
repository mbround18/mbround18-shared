# mbr-contract-kit

Build-time kit for a service's schema crate: export its Rust types to TypeScript, and check the
frontend's generated code against the committed GraphQL contract.

```toml
[dependencies]
mbr-contract-kit = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.1.0" }
```

## What is in the box

| Feature | Gives you |
|---|---|
| `ts` | `export_ts::<Bindings>(dir, &cfg)`: one ts-rs file per type, an `index.ts` barrel and `constants.ts`; 64-bit integers become `number`; stale files are removed; a missing required type, a file-name clash or a `bigint` is an error |
| `graphql` | `canonical_sdl` / `sdl_hash_str`: the canonical SDL behind `CONTRACT_SDL_HASH`, identical to `canonicalSdl` in `@mbround18/contracts` |
| `wasm` | `Tsify`, `wasm_bindgen` and `json_serializer()` for crates also built with wasm-bindgen |

`mk/bindings.mk` adds three Make targets:

- `make bindings`: run the schema crates' `export_bindings` tests, graphql-codegen, then the
  contract-hash script.
- `make bindings-check`: `bindings`, then fail if any generated file differs from the commit.
- `make wasm-check`: every `WASM_CRATES` crate builds for `wasm32-unknown-unknown`.

## A schema crate

```toml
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
include crates/mbr-contract-kit/mk/bindings.mk
```

See `llms.md` for the full reference.
