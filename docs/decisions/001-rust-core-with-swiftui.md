# DEC-001 Rust core, SwiftUI interface, UniFFI between them

Formats, geometry and rendering are in Rust; the interface is SwiftUI with AppKit where needed, see [DEC-031](031-appkit-documents.md).
UniFFI generates the bindings from the Rust code.

**Why:** the demanding part is testable without macOS and safe against damaged files.
The interface feels native.

**Consequences:** the interface between both is coarse-grained.
The core knows neither UI nor GPU.
The Swift part can only be built on macOS.
