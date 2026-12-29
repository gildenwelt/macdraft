.PHONY: help build test lint format test-corpus sample-map icons licenses bindings framework app run sign dmg notarize release clean

CARGO ?= cargo
# make does not read the shell profile, so a rustup installation would not be found.
export PATH := $(HOME)/.cargo/bin:$(PATH)
# The oldest supported system (DEC-012). Package.swift names it as well.
export MACOSX_DEPLOYMENT_TARGET := 14.0

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BINDGEN := $(CARGO) run --release -p macdraft-ffi --features bindgen --bin bindgen --

TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)

# Shipping the app (DEC-040). Nothing secret is written here: the certificate is in the keychain,
# the key for notarization in the ignored folder secrets/, its ids in the environment.
SIGN_IDENTITY ?= Developer ID Application
NOTARY_PROFILE ?= macdraft
SECRETS_DIR := secrets
KEY_ID ?=
ISSUER_ID ?=
NOTARY_KEY ?= $(SECRETS_DIR)/AuthKey_$(KEY_ID).p8
RELEASE_DIR := dist/release
RELEASE_APP := $(RELEASE_DIR)/macDraft.app
DMG := $(RELEASE_DIR)/macDraft-$(VERSION).dmg
DMG_STAGING := $(RELEASE_DIR)/image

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

# One signature over the whole bundle is enough: Rust is linked statically and there is nothing in
# Contents/Frameworks. A copy is signed, so that dist/macDraft.app stays the development state.
sign: app ## Sign a copy of the app with the Developer ID in dist/release (macOS only)
	@security find-identity -v -p codesigning | grep -q "$(SIGN_IDENTITY)" || { \
		echo "There is no certificate \"$(SIGN_IDENTITY)\" in the keychain."; \
		echo "The ones there: security find-identity -v -p codesigning"; \
		exit 1; }
	mkdir -p $(RELEASE_DIR)
	rm -rf $(RELEASE_APP)
	cp -R dist/macDraft.app $(RELEASE_APP)
	codesign --force --timestamp --options runtime --sign "$(SIGN_IDENTITY)" $(RELEASE_APP)
	codesign --verify --strict --verbose=2 $(RELEASE_APP)
	@echo "Signed $(RELEASE_APP)"

dmg: sign ## Put the signed app into a signed disk image (macOS only)
	rm -rf $(DMG_STAGING) $(DMG)
	mkdir -p $(DMG_STAGING)
	cp -R $(RELEASE_APP) $(DMG_STAGING)/
	ln -s /Applications $(DMG_STAGING)/Applications
	hdiutil create -volname macDraft -srcfolder $(DMG_STAGING) -ov -format UDZO $(DMG)
	rm -rf $(DMG_STAGING)
	codesign --force --timestamp --sign "$(SIGN_IDENTITY)" $(DMG)

# The image is submitted, not the app: one run, and the ticket is on what changes computers.
notarize: dmg ## Notarize the disk image and staple its ticket (macOS only)
	@test -n "$(KEY_ID)" -a -n "$(ISSUER_ID)" || { \
		echo "KEY_ID and ISSUER_ID must be set in the environment."; \
		echo "App Store Connect shows both with the API key (Users and Access, Integrations):"; \
		echo "    export KEY_ID=<Key ID>"; \
		echo "    export ISSUER_ID=<Issuer ID>"; \
		exit 1; }
	@test -f "$(NOTARY_KEY)" || { \
		echo "The API key $(NOTARY_KEY) is missing."; \
		echo "Put the .p8 file there that was downloaded with the key; it does not belong into Git."; \
		exit 1; }
	@# Written on every run, so that a new key takes effect at once.
	xcrun notarytool store-credentials $(NOTARY_PROFILE) --key $(NOTARY_KEY) --key-id $(KEY_ID) --issuer $(ISSUER_ID)
	xcrun notarytool submit $(DMG) --keychain-profile $(NOTARY_PROFILE) --wait
	xcrun stapler staple $(DMG)
	xcrun stapler validate $(DMG)
	@echo "Finished $(DMG)"

release: notarize ## Sign, package and notarize in one run (macOS only)

clean: ## Remove build results
	$(CARGO) clean
