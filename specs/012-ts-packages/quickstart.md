# Quickstart: TypeScript Packages and Contract Kit

```bash
# 0. toolchain (once): Node 24, pnpm 10 via corepack, wasm32 target from rust-toolchain.toml
corepack enable && make web-install

# 1. regenerate every contract artefact and verify nothing is stale
make bindings            # cargo test -p example-contracts --features ts -> codegen -> contract-hash
make bindings-check      # same, then `git status --porcelain` over the generated paths must be empty
make wasm-check          # cargo check --target wasm32-unknown-unknown --no-default-features per WASM_CRATES

# 2. unit tests for all packages (< 60 s warm)
make web-check           # pnpm -r check && pnpm -r lint && pnpm -r test

# 3. run the reference frontend against the real BFF
pnpm --filter @mbround18/example-web build
cargo run -p example-service -- --static-dir apps/example-web/dist     # http://localhost:8080
pnpm e2e --project smoke  # or auth | api | wasm; all projects: pnpm e2e

# 4. adopt in another repo (git dep pinned to a tag, no npm publish)
pnpm add "@mbround18/api-client@github:mbround18/mbround18-shared#v0.3.0&path:packages/api-client"
```

Adoption snippets per package live in each `packages/*/README.md` and in `llms-full.txt`
(`make llms` regenerates). Hand-editing anything under `packages/contracts/src/generated*` or
`schema.graphql` fails `make check` and CI.
