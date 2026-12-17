# Architecture

```
platforms/macos/          SwiftUI app: windows, menus, dialogs, input
        │  UniFFI
crates/macdraft-app/      facade: sessions, jobs, settings, view model
        │
crates/macdraft-render/   wgpu renderer for screen and export
        │
crates/macdraft-core/     map format, packs, asset index, geometry, scene
```

Dependencies point downwards only.
Reasons: [DEC-001](../decisions/001-rust-core-with-swiftui.md), [DEC-002](../decisions/002-one-renderer.md).

## Modules

| Crate | Module | Task |
|---|---|---|
| core | `variant` | Parse and write text-encoded vectors, lists and colours |
| core | `json` | Write JSON in the notation of the original |
| core | `texture` | Texture references and the names of companion files |
| core | `map` | Lossless document and typed view of it |
| core | `pack` | Read archives and descriptions |
| core | `library` | Index of all packs, resolve texture paths, companion files |
| core | `report` | Contents of a map, used packs, missing textures |
| core | `geometry` | Smoothing, strips, wall openings, floors, roofs, triangles; no GPU types |
| core | `scene` | Ordered drawing list of a level, missing textures, elements that cannot be drawn |
| render | `images` | Decode, size limits, smaller sizes, preparation for recolouring, placeholder |
| render | `gpu` | Device, pipelines, shaders |
| render | `renderer` | Draw a piece of a scene, textures within the memory limit |
| render | `export` | Tiles, PNG and WebP files |
| app | `session` | One open map |
| app | `jobs` | Background work with progress and cancellation |

A command line tool in `macdraft-app` inspects maps and packs, see [REQ-012](../requirements/012-inspect-from-command-line.md).
It also exports images, see [REQ-013](../requirements/013-export-from-command-line.md).
The crate `macdraft-fixtures` builds synthetic maps and packs and is used by tests only.

## Data flow

1. The app opens a file.
   `map` reads it into a document and typed elements.
2. `library` resolves all texture paths.
   Unresolved ones become problems.
3. `scene` builds the drawing list for the chosen level.
4. The renderer draws the visible part, or tile by tile for an export.

The scene is immutable.
A change of level, pack or option creates a new one.

## Interface to Swift

- Coarse-grained: open, describe, set view, draw, export, cancel.
  No single elements cross the boundary while drawing.
- Swift owns the `CAMetalLayer` and passes its pointer and size.
  Rust draws into it.
  Swift guarantees that the layer outlives the renderer.
- Errors are typed.
  The app turns them into localised text.
  German and English are planned.

## Threads

- Drawing runs on one dedicated render thread.
  The main thread never waits for decoding or export.
- Image decoding uses a worker pool.
  Until a texture is ready, a lower resolution or a neutral area is shown and replaced later.
- An export uses its own render target and waits until all required textures are complete.

## Memory

- Only the file table and metadata of packs are kept, see [DEC-006](../decisions/006-index-packs-lazily.md).
  Contents are read by position, see [DEC-014](../decisions/014-read-packs-by-position.md).
- Textures have a fixed budget, by default one quarter of the physical memory and at most 4 GB.
  The least recently used are dropped first.
- An export uses at most 2 GiB for textures.
  If the textures of a tile need more, it is drawn in several passes.
  Sizes larger than the output are not loaded.
- The pack index is cached in the app's cache folder, keyed by path, size and modification date.

## File access

The user chooses pack folders and maps in system dialogs.
The app stores security-scoped bookmarks so that access also works if the app is sandboxed later.

## Build

Cargo workspace, Swift package and a Makefile as the single entry point: core tests run on Linux and macOS, the app builds on macOS only.
Renderer tests run without a screen, on Linux with a software Vulkan driver.
With musl, threads have a stack too small for that driver; `.cargo/config.toml` enlarges it.
