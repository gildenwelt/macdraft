# DEC-002 One renderer for screen and export, based on wgpu

The renderer is written in Rust with wgpu and uses Metal on macOS.
It draws into a `CAMetalLayer` or into an image.

**Why:** two renderers would drift apart, and an export must show what the screen shows.
With wgpu the same code runs in automated tests without a Mac.

**Rejected:** SwiftUI Canvas and Core Graphics are too slow for terrain blending, recolouring and lights.
Direct Metal would be testable on macOS only.
