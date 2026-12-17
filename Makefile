.PHONY: help build test lint format test-corpus sample-map icons licenses bindings framework app run clean

CARGO ?= cargo
# make does not read the shell profile, so a rustup installation would not be found.
export PATH := $(HOME)/.cargo/bin:$(PATH)
# The oldest supported system (DEC-012). Package.swift names it as well.
export MACOSX_DEPLOYMENT_TARGET := 14.0

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BINDGEN := $(CARGO) run --release -p macdraft-ffi --features bindgen --bin bindgen --

TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)

ifeq ($(shell uname -s),Darwin)
FFI_TARGET := --target aarch64-apple-darwin
FFI_LIBRARY := $(TARGET_DIR)/aarch64-apple-darwin/release/libmacdraft_ffi.a
else
FFI_TARGET :=
FFI_LIBRARY := $(TARGET_DIR)/release/libmacdraft_ffi.a
endif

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
	MACDRAFT_CORPUS="$(abspath $(MACDRAFT_CORPUS))" $(CARGO) test -p macdraft-core -p macdraft-render -p macdraft-app --release --test corpus -- --ignored --nocapture

sample-map: ## Write a synthetic map and its pack to dist/sample
	$(CARGO) run --release -p macdraft-render --example sample_map -- dist/sample

icons: ## Draw the icons of the app and of its files
	$(CARGO) run --release -p macdraft-render --example icons -- platforms/macos/Resources

licenses: ## List the licences of everything that is built into the app
	$(CARGO) run --release -p macdraft-ffi --example licenses -- platforms/macos/Resources/licenses.txt

bindings: ## Generate the Swift code for the interface to Rust
	$(CARGO) build --release -p macdraft-ffi --lib $(FFI_TARGET)
	mkdir -p platforms/macos/Generated/MacDraftCore platforms/macos/Generated/Headers
	$(BINDGEN) $(FFI_LIBRARY) platforms/macos/Generated/MacDraftCore --swift-sources
	$(BINDGEN) $(FFI_LIBRARY) platforms/macos/Generated/Headers --headers
	$(BINDGEN) $(FFI_LIBRARY) platforms/macos/Generated/Headers --modulemap --module-name MacDraftFFI --modulemap-filename module.modulemap

framework: ## Package the Rust library for Swift and Xcode (macOS only)
	@test "$$(uname -s)" = Darwin || { echo "The app can only be built on macOS."; exit 1; }
	$(MAKE) bindings
	rm -rf platforms/macos/Generated/MacDraftFFI.xcframework
	xcodebuild -create-xcframework -library $(FFI_LIBRARY) -headers platforms/macos/Generated/Headers -output platforms/macos/Generated/MacDraftFFI.xcframework

app: framework ## Build dist/macDraft.app (macOS only)
	swift build --package-path platforms/macos -c release --arch arm64
	rm -rf dist/macDraft.app
	mkdir -p dist/macDraft.app/Contents/MacOS dist/macDraft.app/Contents/Resources
	cp "$$(swift build --package-path platforms/macos -c release --arch arm64 --show-bin-path)/macDraft" dist/macDraft.app/Contents/MacOS/
	cp -R platforms/macos/Resources/*.lproj platforms/macos/Resources/*.icns platforms/macos/Resources/licenses.txt dist/macDraft.app/Contents/Resources/
	cp LICENSE.md dist/macDraft.app/Contents/Resources/macdraft-license.txt
	sed -e 's/@VERSION@/$(VERSION)/' -e 's/@MACOS@/$(MACOSX_DEPLOYMENT_TARGET)/' platforms/macos/Resources/Info.plist > dist/macDraft.app/Contents/Info.plist
	codesign --force --sign - dist/macDraft.app
	@echo "Built dist/macDraft.app"

run: app ## Build and start the app (macOS only)
	open dist/macDraft.app

clean: ## Remove build results
	$(CARGO) clean
