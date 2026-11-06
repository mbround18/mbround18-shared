# mbround18-shared — task runner. `make help` lists targets.
# Contract: specs/001-workspace-foundation/contracts/makefile-targets.md

SHELL := /bin/bash
.DEFAULT_GOAL := help

GC_DAYS        ?= 14
GC_DOCKER_KEEP ?= 40GB
BIN            ?= example-service
IMAGE          ?= $(BIN):dev
CARGO_FLAGS    ?= --workspace --locked

.PHONY: help build test lint fmt fmt-check deny doc check check-features llms llms-check gc integration test-integration \
        web-install web-check docker templates-check

help: ## List targets
	@grep -hE '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) | sort | \
		awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}'

build: gc ## Build every crate (runs gc first)
	cargo build $(CARGO_FLAGS)

test: ## Run all tests
	cargo test $(CARGO_FLAGS) --all-features

integration: ## Postgres store tests against a Dockerised database (needs Docker)
	cargo test -p mbr-auth-store-postgres --locked --features integration

test-integration: ## All #[ignore] container tests (postgres, mongo, redis, minio; needs Docker)
	cargo test $(CARGO_FLAGS) --all-features -- --ignored --test-threads=4

lint: ## Clippy, warnings are errors
	cargo clippy $(CARGO_FLAGS) --all-targets --all-features -- -D warnings

fmt: ## Format
	cargo fmt --all

fmt-check: ## Fail on unformatted code
	cargo fmt --all -- --check

deny: ## Licenses, advisories, bans
	cargo deny check

doc: ## Build rustdoc, warnings are errors
	RUSTDOCFLAGS="-D warnings" cargo doc $(CARGO_FLAGS) --no-deps --all-features

llms: ## Regenerate llms.txt and llms-full.txt
	cargo run -q -p xtask -- llms

llms-check: ## Fail if llms.txt is stale
	cargo run -q -p xtask -- llms --check

templates-check: ## Fail if templates/ci.yml drifted from .github/workflows/ci.yml
	@diff <(grep -v 'BIN=' .github/workflows/ci.yml) <(grep -v 'BIN=' templates/ci.yml) \
		&& echo "templates-check: ok"

check: fmt-check lint test deny llms-check templates-check ## Everything CI runs for Rust

check-features: ## Compile the mbr-telemetry feature matrix (every transport alone and together)
	cargo check $(CARGO_FLAGS) -p mbr-telemetry --no-default-features
	cargo check $(CARGO_FLAGS) -p mbr-telemetry --features otlp-http
	cargo check $(CARGO_FLAGS) -p mbr-telemetry --features otlp-grpc
	cargo check $(CARGO_FLAGS) -p mbr-telemetry --features otlp-http,otlp-grpc,axum,json,metrics-text,config-clap,testing
	cargo check $(CARGO_FLAGS) -p mbr-metrics-text --no-default-features
	cargo check $(CARGO_FLAGS) -p mbr-metrics-text --features axum

gc: ## Prune stale target/ output and Docker build cache; never fails
	@if command -v cargo-sweep >/dev/null; then \
		cargo sweep --time $(GC_DAYS) >/dev/null || true; \
	else \
		echo "gc: cargo-sweep is not installed (cargo install cargo-sweep --locked)"; \
	fi
	@if docker info >/dev/null 2>&1; then \
		docker builder prune -f --max-used-space $(GC_DOCKER_KEEP) >/dev/null || true; \
	else \
		echo "gc: Docker is not running; build cache not pruned"; \
	fi

web-install: ## pnpm install (frozen lockfile)
	pnpm install --frozen-lockfile

web-check: ## Typecheck, lint and test every package
	pnpm run check && pnpm run lint && pnpm run test

docker: ## Build the container for BIN (default example-service)
	docker build -f templates/Dockerfile --build-arg BIN=$(BIN) -t $(IMAGE) .
