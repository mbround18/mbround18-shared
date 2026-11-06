# mbr-contract-kit: regenerate and drift-check the TypeScript contract package.
# Contract: specs/012-ts-packages/contracts/contracts-package.md
#
#   include crates/mbr-contract-kit/mk/bindings.mk     # or a vendored copy: include mk/bindings.mk
#
# Override the variables before the `include`. Needs cargo, pnpm, git and the
# wasm32-unknown-unknown target (`rustup target add wasm32-unknown-unknown`).

# Schema crates whose `--features ts` tests call `export_ts` (one `export_bindings` test each).
BINDINGS_CRATES ?= example-contracts
# Crates that must build for wasm32-unknown-unknown with `--no-default-features`.
# `WASM_FEATURES_<crate> := a,b` adds `--features a,b` for that crate.
WASM_CRATES     ?= mbr-contract-kit example-contracts
# The pnpm package holding schema.graphql and the generated files.
CONTRACTS_PKG   ?= packages/contracts
CONTRACTS_NAME  ?= @mbround18/contracts
# Paths `bindings-check` requires to be unchanged after `bindings`.
BINDINGS_PATHS  ?= $(CONTRACTS_PKG)/src/generated-ts $(CONTRACTS_PKG)/src/generated $(CONTRACTS_PKG)/src/contract-hash.ts $(CONTRACTS_PKG)/schema.graphql

.PHONY: bindings bindings-check wasm-check

bindings: ## Regenerate generated-ts/ (export_ts), generated/ (codegen) and contract-hash.ts
	$(foreach c,$(BINDINGS_CRATES),cargo test --locked -p $(c) --features ts &&) true
	pnpm --filter $(CONTRACTS_NAME) run codegen
	pnpm --filter $(CONTRACTS_NAME) run contract-hash

bindings-check: bindings ## Fail if `make bindings` changes any committed generated file
	@dirty="$$(git status --porcelain -- $(BINDINGS_PATHS))"; \
	if [ -n "$$dirty" ]; then \
		echo "bindings-check: generated files differ from the commit; run 'make bindings' and commit:"; \
		echo "$$dirty"; exit 1; \
	fi

wasm-check: ## Every WASM_CRATES crate builds for wasm32-unknown-unknown
	$(foreach c,$(WASM_CRATES),cargo check --locked --target wasm32-unknown-unknown -p $(c) --no-default-features$(if $(WASM_FEATURES_$(c)), --features $(WASM_FEATURES_$(c))) &&) true
