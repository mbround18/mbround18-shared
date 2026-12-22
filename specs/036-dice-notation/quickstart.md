# Quickstart: checking mbr-dice

```bash
cargo test -p mbr-dice                                   # unit, notation, hostile input, stored rolls
wasm-pack test --node crates/mbr-dice --features wasm    # the same case table in WebAssembly
cargo clippy -p mbr-dice --all-targets --all-features -- -D warnings
```

Then follow the example in `docs/guides/dice.md`.
