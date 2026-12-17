# DEC-019 Swift package without an Xcode project

The app in `platforms/macos/` is a Swift package.
The Makefile builds the Rust library, generates the Swift code, packs both as an XCFramework and assembles the app bundle.
Generated files are not part of the repository.

**Why:** an Xcode project is a large generated file that is hard to review and to merge.
A package is a short text file and can still be opened in Xcode.
The app can be built with one command.

**Consequences:** `make framework` must have run before the package is opened in Xcode.
Started from Xcode, the app has no bundle: document types and translations are missing.
The bundle is signed locally and runs only on the Mac that built it.
Giving it to others needs a developer account and a review of [DEC-005](005-third-party-note-is-informational.md).
The oldest supported system is named in the Makefile and in `Package.swift`.
