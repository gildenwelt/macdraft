.PHONY: help build test lint format test-corpus clean

CARGO ?= cargo
# make does not read the shell profile, so a rustup installation would not be found.
export PATH := $(HOME)/.cargo/bin:$(PATH)

help: ## Show this help
	@awk 'BEGIN {FS = ":.*## "} /^[a-z-]+:.*## / {printf "  %-14s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

build: ## Build the library and the command line tool
	$(CARGO) build --workspace --release

test: ## Run all tests with synthetic data
	$(CARGO) test --workspace

lint: ## Check formatting and run clippy
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings

format: ## Format the source code
	$(CARGO) fmt --all

test-corpus: ## Test against real files in $MACDRAFT_CORPUS (folders maps and packs)
	@test -n "$(MACDRAFT_CORPUS)" || { echo "Set MACDRAFT_CORPUS to a folder with maps/ and packs/."; exit 1; }
	MACDRAFT_CORPUS="$(abspath $(MACDRAFT_CORPUS))" $(CARGO) test -p macdraft-core -p macdraft-render --release --test corpus -- --ignored --nocapture

clean: ## Remove build results
	$(CARGO) clean
