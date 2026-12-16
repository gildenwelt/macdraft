# DEC-012 Apple silicon, macOS 14 or later

**Why:** one architecture simplifies build, tests and memory assumptions.
macOS 14 offers the SwiftUI features needed for input and windows.

**Consequences:** Intel Macs are not supported.
The minimum version is set in one place and used by Cargo, the Swift package and the app bundle.
