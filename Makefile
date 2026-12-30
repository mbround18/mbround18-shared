# mbround18-shared — task runner. `make help` lists targets.
# Contract: specs/001-workspace-foundation/contracts/makefile-targets.md

SHELL := /bin/bash
.DEFAULT_GOAL := help

GC_DAYS        ?= 14
GC_DOCKER_KEEP ?= 40GB
# scripts/gc-incremental.sh reads GC_INCREMENTAL_KEEP (default 2 per crate) and GC_INCREMENTAL_MAX_MB (default 20480 per profile).
# scripts/gc-build-dir.sh prunes target/*/build/<crate>/<hash>/ dirs: the newest GC_BUILD_KEEP (default 3)
# per build unit stay, and of the rest those idle for GC_DAYS go (spec 020).
BIN            ?= example-service
IMAGE          ?= $(BIN):dev
CARGO_FLAGS    ?= --workspace --locked
# mbr-imagegen's local-cuda/local-flash-attn need the CUDA toolkit, so --all-features skips the
# crate and it is built with every feature that runs on a CPU; `make test-gpu` covers the rest.
IMAGEGEN_CPU  := -p mbr-imagegen --locked --features comfyui,sd-server,mem,testkit,local,upscale
# mbr-videogen (023) has the same CUDA features, so it gets the same treatment.
VIDEOGEN_CPU  := -p mbr-videogen --locked --features mem,testkit,local,compose
# The playground's `gpu` feature turns the same ones on.
PLAYGROUND_CPU := -p playground --locked
GPU_EXCLUDES  := --exclude mbr-imagegen --exclude mbr-videogen --exclude playground
# sccache, opt-in: RUSTC_WRAPPER=sccache only when sccache is on PATH (an existing RUSTC_WRAPPER wins).
ifneq ($(shell command -v sccache 2>/dev/null),)
export RUSTC_WRAPPER ?= sccache
endif
CLEAN_HOUSE ?= ./scripts/clean-house.sh

# 012 contract kit: `bindings`, `bindings-check`, `wasm-check` (crates/mbr-contract-kit/mk/bindings.mk).
# wasm-check also covers 010's contract module and the mbr-flags core.
WASM_CRATES := mbr-contract-kit example-contracts mbr-graphql-axum mbr-flags mbr-offline \
               mbr-codes mbr-people mbr-encounters mbr-gatherings mbr-annotations mbr-export mbr-capture-wasm \
               mbr-textcheck mbr-event-feeds mbr-dice mbr-storyboard mbr-release-signing
WASM_FEATURES_mbr-contract-kit  := wasm
WASM_FEATURES_example-contracts := wasm
WASM_FEATURES_mbr-graphql-axum  := contract
WASM_FEATURES_mbr-offline       := wasm
WASM_FEATURES_mbr-codes := wasm
WASM_FEATURES_mbr-people := wasm
WASM_FEATURES_mbr-encounters := wasm
WASM_FEATURES_mbr-gatherings := wasm
WASM_FEATURES_mbr-annotations := wasm
WASM_FEATURES_mbr-export := wasm
WASM_FEATURES_mbr-dice := wasm
# 014: mbr-offline exports its wire types to packages/offline/src/generated as well.
# 015: the capture crates export to packages/capture/src/generated/<crate>.
BINDINGS_CRATES := example-contracts mbr-offline mbr-codes mbr-people mbr-encounters mbr-gatherings mbr-annotations mbr-export
BINDINGS_PATHS  := packages/contracts/src/generated-ts packages/contracts/src/generated packages/contracts/src/contract-hash.ts packages/contracts/schema.graphql packages/offline/src/generated \
                   packages/capture/src/generated
include crates/mbr-contract-kit/mk/bindings.mk

# 007 storage: adapters that must never depend on a Postgres driver, and every storage crate.
NON_PG_STORAGE_CRATES := mbr-seal mbr-blob-core mbr-blob-fs mbr-blob-s3 mbr-cache-redis mbr-store-mongo mbr-auth-store-mongo
# 015: the encounter-capture crates; without `postgres` none of them pulls sqlx.
CAPTURE_CRATES        := mbr-tenancy mbr-codes mbr-people mbr-encounters mbr-gatherings mbr-annotations mbr-export
CAPTURE_PG_CRATES     := mbr-tenancy mbr-people mbr-encounters mbr-gatherings mbr-annotations
STORAGE_CRATES        := mbr-store-core mbr-store-postgres mbr-store-mongo mbr-blob-core mbr-blob-s3 mbr-blob-fs mbr-seal mbr-cache-redis mbr-store-testkit

.PHONY: playground playground-text playground-voice playground-voices playground-music playground-image playground-stop dice-wasm-test release-version changelog feeds mbr-install schema-check schema-bless e2e help build test test-gpu lint fmt fmt-check deny doc check check-features llms llms-check gc gc-incremental gc-build-dir clean-house integration integration-events test-integration \
        web-install web-check node-js install-check offline-wasm offline-wasm-test capture-wasm capture-wasm-test docker templates-check deps-check k8s-check probe-build kind-integration

help: ## List targets
	@grep -hE '^[a-zA-Z0-9_-]+:.*?## ' $(MAKEFILE_LIST) | sort | \
		awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}'

build: gc ## Build every crate (runs gc first)
	cargo build $(CARGO_FLAGS)

test: gc-incremental ## Run all tests (removes this repo's test containers afterwards)
	cargo test $(CARGO_FLAGS) --all-features $(GPU_EXCLUDES); rc=$$?; \
		if [ $$rc -eq 0 ]; then cargo test $(IMAGEGEN_CPU); rc=$$?; fi; \
		if [ $$rc -eq 0 ]; then cargo test $(VIDEOGEN_CPU); rc=$$?; fi; \
		if [ $$rc -eq 0 ]; then cargo test $(PLAYGROUND_CPU); rc=$$?; fi; \
		$(CLEAN_HOUSE) --quiet; exit $$rc

test-gpu: ## GPU tests: needs CUDA, MBR_IMAGEGEN_MODEL_DIR (Z-Image-Turbo, bf16 copy best) and MBR_VIDEOGEN_MODEL_DIR (LTX-Video 0.9.8); set CANDLE_FLASH_ATTN_BUILD_DIR to cache the ~45 min kernel build
	cargo test -p mbr-imagegen --locked --release --features local-flash-attn,upscale,mem,testkit \
		--test local_gpu -- --ignored --test-threads=1 --nocapture
	cargo test -p mbr-videogen --locked --release --features local-flash-attn,mem,testkit \
		--test local_gpu -- --ignored --test-threads=1 --nocapture
	cargo test -p mbr-videogen --locked --release --features local-flash-attn,mem,testkit,compose \
		--test shared_gpu -- --ignored --nocapture

PLAYGROUND_ARGS ?=
PLAYGROUND_FEATURES ?= gpu
PLAYGROUND_COMPOSE := docker compose -f apps/playground/compose.yaml
# clang can pick a gcc folder without libstdc++; point the linker at the one g++ uses.
playground: gc-incremental ## Generation playground on this machine's GPU (http://127.0.0.1:8090; PLAYGROUND_FEATURES= for sample pictures without CUDA)
	pnpm --filter @mbround18/playground-web build
	LIBRARY_PATH="$$(dirname "$$(g++ -print-file-name=libstdc++.so)")$${LIBRARY_PATH:+:$$LIBRARY_PATH}" \
		cargo build --release --locked -p playground --features "$(PLAYGROUND_FEATURES)"
	./target/release/playground --static-dir apps/playground-web/dist $(PLAYGROUND_ARGS)

PLAYGROUND_TEXT_MODEL ?= gemma3:12b
playground-text: ## Start the playground's language model (Ollama in Docker; ~8 GB download the first time)
	$(PLAYGROUND_COMPOSE) up -d --wait text
	$(PLAYGROUND_COMPOSE) exec -T text ollama pull $(PLAYGROUND_TEXT_MODEL)

playground-voice: ## Start the playground's narrator (Kokoro in Docker, on the CPU; ~5 GB image the first time)
	$(PLAYGROUND_COMPOSE) up -d --wait voice

PLAYGROUND_VOICES_DIR ?= $(HOME)/.cache/mbr-playground/voice
playground-voices: ## Start the playground's voice maker, which gives characters voices of their own (Qwen3-TTS in Docker, on the CPU; ~4.5 GB of models the first time, 8 GB of memory while it runs)
	apps/playground/voice/fetch-models.sh "$(PLAYGROUND_VOICES_DIR)"
	PLAYGROUND_VOICES_DIR="$(PLAYGROUND_VOICES_DIR)" $(PLAYGROUND_COMPOSE) up -d --wait voice-design voice-read

PLAYGROUND_MUSIC_DIR ?= $(HOME)/.cache/mbr-playground/music
playground-music: ## Start the playground's composer (ACE-Step 1.5 in Docker, on the GPU; ~8 GB of models and a CUDA build the first time)
	apps/playground/music/fetch-models.sh "$(PLAYGROUND_MUSIC_DIR)"
	PLAYGROUND_MUSIC_DIR="$(PLAYGROUND_MUSIC_DIR)" $(PLAYGROUND_COMPOSE) up -d --wait music

PLAYGROUND_IMAGE_DIR ?= $(HOME)/.cache/mbr-playground/image
playground-image: ## Start the playground's painter, which keeps characters and places the same (FLUX.2 klein in Docker, on the GPU; ~9 GB of models the first time)
	apps/playground/image/fetch-models.sh "$(PLAYGROUND_IMAGE_DIR)"
	PLAYGROUND_IMAGE_DIR="$(PLAYGROUND_IMAGE_DIR)" $(PLAYGROUND_COMPOSE) up -d --wait image
	@curl -fsS -o /dev/null --retry 60 --retry-delay 2 --retry-all-errors "http://127.0.0.1:$${PLAYGROUND_IMAGE_PORT:-8086}/sdcpp/v1/capabilities" 2>/dev/null \
		|| { echo "The painter didn't start: $(PLAYGROUND_COMPOSE) logs image"; exit 1; }

playground-stop: ## Stop the playground's language model, narrator, voice maker, composer and painter (downloads are kept)
	$(PLAYGROUND_COMPOSE) down

integration: ## Postgres store tests (auth, idempotency, the 015 capture crates and example-service migrations) against Docker
	cargo test -p mbr-auth-store-postgres --locked --features integration; rc=$$?; \
		if [ $$rc -eq 0 ]; then cargo test -p mbr-idempotency --locked --features integration -- --ignored; rc=$$?; fi; \
		if [ $$rc -eq 0 ]; then cargo test --locked $(foreach c,$(CAPTURE_PG_CRATES),-p $(c)) \
			--features "$(foreach c,$(CAPTURE_PG_CRATES),$(c)/integration)" --test pg -- --ignored; rc=$$?; fi; \
		if [ $$rc -eq 0 ]; then cargo test --locked -p example-service --test migrations -- --ignored; rc=$$?; fi; \
		$(CLEAN_HOUSE) --quiet; exit $$rc

integration-events: ## NATS JetStream, KV and outbox tests against Docker containers (needs Docker)
	cargo test --locked -p mbr-events-nats -p mbr-events-outbox -p mbr-events-testkit --all-features -- --ignored --test-threads=2; \
		rc=$$?; $(CLEAN_HOUSE) --quiet; exit $$rc

test-integration: ## All #[ignore] container tests (postgres, mongo, redis, minio; needs Docker)
	cargo test $(CARGO_FLAGS) --all-features $(GPU_EXCLUDES) -- --ignored --test-threads=4; rc=$$?; $(CLEAN_HOUSE) --quiet; exit $$rc

# kustomize: the standalone binary when installed, else kubectl's built-in copy.
KUSTOMIZE ?= $(shell command -v kustomize >/dev/null 2>&1 && echo kustomize build || echo kubectl kustomize)
KUBECONFORM ?= kubeconform
PROBE_TARGET ?= x86_64-unknown-linux-musl
# Cross-building locally: PROBE_BUILD="cargo zigbuild" (CI builds natively per architecture).
PROBE_BUILD  ?= cargo build
K8S_DIR ?= templates/k8s
# Kept in the repository so the check needs no download; its README says how to add a kind.
K8S_SCHEMAS := templates/k8s-schemas
# Container hardening every rendered Deployment must keep (SC-006); kubeconform cannot see a missing optional field.
K8S_HARDENING := 'readOnlyRootFilesystem: true' 'allowPrivilegeEscalation: false' 'runAsNonRoot: true' 'type: RuntimeDefault' '- ALL'

# Renders K8S_DIR into target/k8s-check, overwritten in place on every run and kept for inspection.
k8s-check: ## Check templates/k8s for plaintext secrets, render it with example values, check hardening, validate schemas (kubeconform; skipped locally if absent)
	@test -d $(K8S_DIR) || { echo "$(K8S_DIR) not found"; exit 1; }
	@node packages/k8s-sops-check/src/cli.js --root $(K8S_DIR) $$(git ls-files -co --exclude-standard $(K8S_DIR) | sed 's#^$(K8S_DIR)/##')
	@mkdir -p target/k8s-check && cp -rT $(K8S_DIR) target/k8s-check
	@cp target/k8s-check/secrets/__APP__.sops.env.example target/k8s-check/secrets/example-service.sops.env
	@find target/k8s-check -type f -name '*.yaml' -exec sed -i 's/__APP__/example-service/g; s/__NAMESPACE__/example/g; s#__IMAGE__#mbround18/example-service#g; s/__IMAGE_TAG__/sha-0000000/g; s/__HOST__/example.boop.ninja/g' {} +
	@$(KUSTOMIZE) target/k8s-check > target/k8s-check.rendered.yaml
	@node packages/k8s-sops-check/src/cli.js --render example target/k8s-check.rendered.yaml --no-namespace
	@if grep -nE '__[A-Z_]+__' target/k8s-check.rendered.yaml; then echo "placeholder survived rendering"; exit 1; fi
	@for want in $(K8S_HARDENING); do \
	  grep -qF -- "$$want" target/k8s-check.rendered.yaml || { echo "hardening missing from rendered manifests: $$want"; exit 1; }; \
	done
	@if command -v $(KUBECONFORM) >/dev/null 2>&1; then \
	  $(KUBECONFORM) -strict -summary \
	    -schema-location '$(K8S_SCHEMAS)/{{.ResourceKind}}{{.KindSuffix}}.json' \
	    target/k8s-check.rendered.yaml; \
	elif [ -n "$$CI" ]; then echo "kubeconform is required in CI"; exit 1; \
	else echo "note: kubeconform not installed; schema validation skipped (CI runs it)"; fi

KIND_CLUSTER ?= mbr-shared-it
KIND_NODE    ?= kindest/node:v1.33.1
GATEWAY_API  ?= https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.3.0/standard-install.yaml
KIND_KUBECONFIG := $(CURDIR)/target/kind-kubeconfig

# Throwaway kind cluster; kept between runs (delete with `kind delete cluster --name $(KIND_CLUSTER)`).
kind-integration: k8s-check ## Deploy the rendered template to a kind cluster and wait for Ready (needs kind + Docker)
	@kind get clusters 2>/dev/null | grep -qx $(KIND_CLUSTER) || kind create cluster --name $(KIND_CLUSTER) --image $(KIND_NODE) --wait 120s
	@kind get kubeconfig --name $(KIND_CLUSTER) > $(KIND_KUBECONFIG)
	KUBECONFIG=$(KIND_KUBECONFIG) kubectl apply --server-side -f $(GATEWAY_API)
	$(MAKE) --no-print-directory docker IMAGE=mbround18/example-service:sha-0000000
	kind load docker-image mbround18/example-service:sha-0000000 --name $(KIND_CLUSTER)
	MBR_KUBE_IT=1 KUBECONFIG=$(KIND_KUBECONFIG) cargo test -p mbr-kube --locked --features integration --test integration_kind -- --ignored

probe-build: ## Build the static mbr-probe for PROBE_TARGET (default x86_64 musl); assert static linking and < 2 MiB
	$(PROBE_BUILD) -p mbr-probe --locked --profile probe --target $(PROBE_TARGET)
	@bin=target/$(PROBE_TARGET)/probe/mbr-probe; \
	  file "$$bin" | grep -qE 'statically linked|static-pie linked' || { file "$$bin"; echo "mbr-probe is not statically linked"; exit 1; }; \
	  size=$$(stat -c %s "$$bin"); echo "mbr-probe: $$size bytes, static"; \
	  test $$size -lt 2097152 || { echo "mbr-probe exceeds 2 MiB"; exit 1; }

lint: gc-incremental ## Clippy, warnings are errors
	cargo clippy $(CARGO_FLAGS) --all-targets --all-features $(GPU_EXCLUDES) -- -D warnings
	cargo clippy $(IMAGEGEN_CPU) --all-targets -- -D warnings
	cargo clippy $(VIDEOGEN_CPU) --all-targets -- -D warnings
	cargo clippy $(PLAYGROUND_CPU) --all-targets -- -D warnings

fmt: ## Format
	cargo fmt --all

fmt-check: ## Fail on unformatted code
	cargo fmt --all -- --check

deny: ## Licenses, advisories, bans
	cargo deny check

doc: ## Build rustdoc, warnings are errors
	RUSTDOCFLAGS="-D warnings" cargo doc $(CARGO_FLAGS) --no-deps --all-features $(GPU_EXCLUDES)
	RUSTDOCFLAGS="-D warnings" cargo doc $(IMAGEGEN_CPU) --no-deps
	RUSTDOCFLAGS="-D warnings" cargo doc $(VIDEOGEN_CPU) --no-deps
	RUSTDOCFLAGS="-D warnings" cargo doc $(PLAYGROUND_CPU) --no-deps

feeds: ## Refresh mbr-toolchain's embedded release snapshot from endoflife.date and GitHub (network)
	cargo run -q -p mbr-toolchain --features fetch --example refresh-feeds -- crates/mbr-toolchain/feeds

mbr-install: ## Install the mbr CLI from this checkout
	cargo install --path apps/mbr --locked

llms: ## Regenerate llms.txt and llms-full.txt
	cargo run -q -p xtask -- llms

llms-check: ## Fail if llms.txt is stale
	cargo run -q -p xtask -- llms --check

changelog: ## Check the entries in changelog.d and print what the next release would list
	@cargo run -q -p xtask -- changelog

templates-check: ## Fail if templates/ci.yml drifted from .github/workflows/ci.yml
	@diff <(grep -v 'BIN=' .github/workflows/ci.yml) <(grep -v 'BIN=' templates/ci.yml) \
		&& echo "templates-check: ok"

deps-check: ## Non-Postgres storage crates carry no sqlx/tokio-postgres; storage crates and mbr-kube build with no default features (mbr-kube then has no kube deps); mbr-toolchain has no reqwest without fetch; mbr-mail has no lettre/reqwest without features
	@for c in $(NON_PG_STORAGE_CRATES); do \
		for d in sqlx tokio-postgres; do \
			if cargo tree -e normal --all-features -p $$c -i $$d 2>/dev/null | grep -q .; then \
				echo "deps-check: $$c pulls $$d" >&2; exit 1; \
			fi; \
		done; \
	done
	@for c in $(STORAGE_CRATES); do \
		cargo check --locked -p $$c --no-default-features || exit 1; \
	done
	@# 009 SC-005: mbr-kube without features is PodEnv + Error, no Kubernetes dependencies.
	@if cargo tree --locked -p mbr-kube --no-default-features -e features | grep -qE 'kube-runtime|kube-client'; then \
		echo "deps-check: mbr-kube --no-default-features pulls kube" >&2; exit 1; \
	fi
	cargo check --locked -p mbr-kube --no-default-features
	@# 014: the idempotency layer without `postgres` is the mem store only, no sqlx.
	@if cargo tree --locked -p mbr-idempotency --no-default-features -e normal,build -i sqlx 2>/dev/null | grep -q .; then \
		echo "deps-check: mbr-idempotency --no-default-features pulls sqlx" >&2; exit 1; \
	fi
	@# 014: the resumable upload core without `axum` carries no HTTP framework.
	@if cargo tree --locked -p mbr-resumable --no-default-features -e normal,build -i axum 2>/dev/null | grep -q .; then \
		echo "deps-check: mbr-resumable --no-default-features pulls axum" >&2; exit 1; \
	fi
	@# 013 FR-011: the default mbr-toolchain build is offline (no HTTP client).
	@if cargo tree --locked -p mbr-toolchain -e normal | grep -q reqwest; then \
		echo "deps-check: mbr-toolchain without fetch pulls reqwest" >&2; exit 1; \
	fi
	@# 015 T059: each capture crate without default features carries no sqlx.
	@for c in $(CAPTURE_CRATES); do \
		if cargo tree --locked -p $$c --no-default-features -e normal,build -i sqlx 2>/dev/null | grep -q .; then \
			echo "deps-check: $$c --no-default-features pulls sqlx" >&2; exit 1; \
		fi; \
	done
	@# 017: mbr-mail without features is the port only: no SMTP client, no HTTP client.
	@if cargo tree --locked -p mbr-mail --no-default-features -e normal | grep -qE '^.* (lettre|reqwest) '; then \
		echo "deps-check: mbr-mail --no-default-features pulls lettre or reqwest" >&2; exit 1; \
	fi
	@# 052 FR-008: an approval can be verified without the store, configuration, runtime or web framework.
	@if cargo tree --locked -p mbr-auth-passkeys-verify --all-features -e normal,build --prefix none \
			| grep -E '^(mbr-auth-core|mbr-config|mbr-testkit|tokio|axum|sqlx) '; then \
		echo "deps-check: mbr-auth-passkeys-verify pulls the crates above" >&2; exit 1; \
	fi
	@# 054: a program that signs in doesn't compile the server or a web framework.
	@if cargo tree --locked -p mbr-auth-native --all-features -e normal,build --prefix none \
			| grep -E '^(mbr-auth-server|axum|sqlx) '; then \
		echo "deps-check: mbr-auth-native pulls the crates above" >&2; exit 1; \
	fi
	@echo "deps-check: ok"

schema-check: ## Fail if packages/contracts/schema.graphql drifted from the example service's schema
	cargo test -p example-service --test schema_contract --locked

schema-bless: ## Rewrite packages/contracts/schema.graphql from the schema (refused when CI is set)
	EXAMPLE_SCHEMA_BLESS=1 cargo test -p example-service --test schema_contract --locked

check: fmt-check lint test deny llms-check templates-check deps-check bindings-check wasm-check ## Everything CI runs for Rust

check-features: ## Compile the mbr-telemetry, mbr-imagegen and mbr-videogen (CPU) feature matrices
	cargo check --locked -p mbr-telemetry --no-default-features
	cargo check --locked -p mbr-imagegen --no-default-features
	cargo check --locked -p mbr-imagegen --features local
	cargo check --locked -p mbr-imagegen --features local,upscale
	cargo check --locked -p mbr-imagegen --features comfyui,sd-server,mem,testkit,local,upscale
	cargo check --locked -p mbr-videogen --no-default-features
	cargo check --locked -p mbr-videogen --features mem
	cargo check --locked -p mbr-videogen --features testkit
	cargo check --locked -p mbr-videogen --features local
	cargo check --locked -p mbr-videogen --features compose
	cargo check --locked -p mbr-telemetry --features otlp-http
	cargo check --locked -p mbr-telemetry --features otlp-grpc
	cargo check --locked -p mbr-telemetry --features otlp-http,otlp-grpc,axum,json,metrics-text,config-clap,testing
	cargo check --locked -p mbr-metrics-text --no-default-features
	cargo check --locked -p mbr-metrics-text --features axum

release-version: ## Bump every version for a release: make release-version V=x.y.z (then review, land, tag)
	@scripts/release-version.sh $(V)

clean-house: ## Remove this repo's test containers, then gc (safe while other projects run)
	@$(CLEAN_HOUSE)
	@$(MAKE) --no-print-directory gc

gc-incremental: ## Cap target/*/incremental (newest builds per crate, size limit); skips a profile that is building
	@scripts/gc-incremental.sh

gc-build-dir: ## Prune build/<crate>/<hash>/ dirs past GC_BUILD_KEEP per unit or idle for GC_DAYS (cargo-sweep misses them); skips a profile that is building
	@GC_DAYS=$(GC_DAYS) scripts/gc-build-dir.sh

gc: gc-incremental gc-build-dir ## Prune stale target/ output and Docker build cache; never fails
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

node-js: ## Regenerate packages/*/lib, the JavaScript Node loads for the config packages
	node scripts/node-js.mjs

install-check: ## Install the config packages from HEAD into an empty project and load them (needs the npm registry)
	scripts/install-check.sh

# 014: the mbr-offline policy core as WASM for @mbround18/offline (gitignored output).
# --no-opt: wasm-pack's bundled wasm-opt rejects the bulk-memory ops rustc now emits; cargo
# already optimises (opt-level "s", fat LTO).
OFFLINE_WASM_FLAGS := --no-pack --no-opt --out-name mbr_offline --profile wasm-release

offline-wasm: ## Build mbr-offline to packages/offline/wasm (browser) and wasm-node (vitest)
	wasm-pack build crates/mbr-offline --target web --out-dir ../../packages/offline/wasm $(OFFLINE_WASM_FLAGS) -- --features wasm
	wasm-pack build crates/mbr-offline --target nodejs --out-dir ../../packages/offline/wasm-node $(OFFLINE_WASM_FLAGS) -- --features wasm
	@# --no-pack writes no package.json: name the web build (viteWasmAlias looks for it) and mark the
	@# node build CommonJS, since packages/offline is "type": "module".
	printf '%s\n' '{ "name": "@mbround18/offline-wasm", "type": "module", "main": "mbr_offline.js", "types": "mbr_offline.d.ts", "sideEffects": false }' > packages/offline/wasm/package.json
	printf '%s\n' '{ "name": "@mbround18/offline-wasm", "type": "commonjs", "main": "mbr_offline.js", "types": "mbr_offline.d.ts" }' > packages/offline/wasm-node/package.json

offline-wasm-test: offline-wasm ## Policy fixtures through WASM: wasm-bindgen tests, then the @mbround18/offline suite
	wasm-pack test --node crates/mbr-offline --features wasm
	pnpm --filter @mbround18/offline test

# 015: the capture crates as one WASM module for @mbround18/capture (crates/mbr-capture-wasm, R9).
CAPTURE_WASM_FLAGS := --no-pack --no-opt --out-name mbr_capture --profile wasm-release
# Crates with wasm-bindgen tests (tests/wasm.rs).
CAPTURE_WASM_TESTED := mbr-codes mbr-annotations mbr-export

capture-wasm: ## Build mbr-capture-wasm to packages/capture/wasm (browser) and wasm-node (vitest)
	wasm-pack build crates/mbr-capture-wasm --target web --out-dir ../../packages/capture/wasm $(CAPTURE_WASM_FLAGS)
	wasm-pack build crates/mbr-capture-wasm --target nodejs --out-dir ../../packages/capture/wasm-node $(CAPTURE_WASM_FLAGS)
	printf '%s\n' '{ "name": "@mbround18/capture-wasm", "type": "module", "main": "mbr_capture.js", "types": "mbr_capture.d.ts", "sideEffects": false }' > packages/capture/wasm/package.json
	printf '%s\n' '{ "name": "@mbround18/capture-wasm", "type": "commonjs", "main": "mbr_capture.js", "types": "mbr_capture.d.ts" }' > packages/capture/wasm-node/package.json

capture-wasm-test: capture-wasm ## Capture fixtures through WASM: wasm-bindgen tests per crate, then the @mbround18/capture suite
	$(foreach c,$(CAPTURE_WASM_TESTED),wasm-pack test --node crates/$(c) --features wasm &&) true
	pnpm --filter @mbround18/capture test

dice-wasm-test: ## Dice fixtures through WASM (crates/mbr-dice/fixtures/rolls.json)
	wasm-pack test --node crates/mbr-dice --features wasm

e2e: offline-wasm capture-wasm ## Playwright suites (apps/example-web against the built example service)
	# Build the servers first: Playwright's webServer timeout should cover startup, not a cold compile.
	cargo build -q -p example-service --bin example-service --example fake_idp
	pnpm e2e

e2e-a11y: ## @mbround18/a11y Playwright specs (Chromium, no server or Rust build)
	pnpm --filter @mbround18/a11y e2e

docker: ## Build the container for BIN (default example-service)
	docker build -f templates/Dockerfile --build-arg BIN=$(BIN) -t $(IMAGE) .
