# mk/mcp.mk — shared development and installation targets for an MCP server repo.
#
# Include it from the repo's Makefile after naming the binary:
#
#   MCP_BIN     := dockerops-mcp      # required: binary name, built from apps/$(MCP_BIN)
#   MCP_TARGETS ?= claude             # space-separated: claude gemini copilot
#   MCP_ARGS    ?=                    # arguments the assistant passes to the server
#   MCP_ENV     ?=                    # KEY=VALUE pairs for the server's environment
#   include mk/mcp.mk
#
# `make install` is the one that matters: the registered MCP server runs the
# installed binary, so every code change needs a reinstall before an agent
# sees it. The config merge is done by `mbr-mcp-install`, which this file never
# installs for you.

ifndef MCP_BIN
$(error MCP_BIN is not set; set it to the server binary name before including mk/mcp.mk)
endif

CARGO       ?= cargo
MCP_APP     ?= apps/$(MCP_BIN)
MCP_TARGETS ?= claude
MCP_ARGS    ?=
MCP_ENV     ?=
MCP_INSTALL ?= mbr-mcp-install
MCP_INSTALL_HINT := cargo install --locked --git https://github.com/mbround18/mbround18-shared mbr-mcp-install --features cli
MCP_TARGET_FLAGS := $(foreach t,$(MCP_TARGETS),--targets $(t))

# Fails the recipe with an install hint when mbr-mcp-install is not on PATH.
define mcp_require_installer
	@command -v $(MCP_INSTALL) >/dev/null 2>&1 || { \
		echo "$(MCP_INSTALL) not found on PATH; install it with: $(MCP_INSTALL_HINT)" >&2; \
		exit 1; }
endef

.DEFAULT_GOAL := help

.PHONY: help
help: ## List the available targets
	@grep -hE '^[a-z-]+:.*?## ' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*?## "} {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'

.PHONY: install
install: ## Build in release mode, install the server onto PATH and register it with MCP_TARGETS
	$(mcp_require_installer)
	$(CARGO) install --path $(MCP_APP) --locked --force
	$(MCP_INSTALL) add $(MCP_BIN) --command $(MCP_BIN) $(MCP_TARGET_FLAGS) $(MCP_ARGS:%=--args %) $(MCP_ENV:%=--env %)

.PHONY: uninstall
uninstall: ## Unregister the server from MCP_TARGETS and remove the installed binary
	$(mcp_require_installer)
	$(MCP_INSTALL) remove $(MCP_BIN) $(MCP_TARGET_FLAGS)
	$(CARGO) uninstall $(MCP_BIN)

.PHONY: build
build: ## Debug build of the whole workspace
	$(CARGO) build --workspace

.PHONY: test
test: ## Unit and end-to-end tests (no daemon required)
	$(CARGO) test --workspace

.PHONY: lint
lint: ## Clippy across every target, warnings denied
	$(CARGO) clippy --workspace --all-targets -- -D warnings

.PHONY: fmt
fmt: ## Format the workspace
	$(CARGO) fmt --all

.PHONY: fmt-check
fmt-check: ## Fail if anything is unformatted
	$(CARGO) fmt --all --check

.PHONY: check
check: fmt-check lint test ## Everything CI would run

.PHONY: clean
clean: ## Remove build artifacts
	$(CARGO) clean
