# Architecture

```
platforms/macos/          AppKit and SwiftUI app: windows, menus, dialogs, input
        │  UniFFI
crates/macdraft-ffi/      interface to Swift, only translates
        │
crates/macdraft-app/      sessions, shared packs, view of each window
        │
crates/macdraft-render/   wgpu renderer for screen and export
        │
crates/macdraft-core/     map format, packs, asset index, geometry, scene
```

Dependencies point downwards only.
Reasons: [DEC-001](../decisions/001-rust-core-with-swiftui.md), [DEC-002](../decisions/002-one-renderer.md), [DEC-018](../decisions/018-unsafe-only-in-the-bridge.md).

## Modules

| Crate | Module | Task |
|---|---|---|
| core | `variant` | Parse and write text-encoded vectors, lists and colours |
| core | `json` | Write JSON in the notation of the original |
| core | `texture` | Texture references and the names of companion files |
| core | `map` | Lossless document and typed view of it |
| core | `pack` | Read archives and descriptions |
| core | `library` | Index of all packs, resolve texture paths, companion files |
| core | `browse` | Find objects, paths and walls in the packs by words, pack and tag |
| core | `edit` | Changes of objects, paths and walls and their opposites; doors follow their wall, see [DEC-030](../decisions/030-edits-with-opposites.md) |
| core | `pick` | Objects, paths and walls at a point or in a rectangle |
| core | `report` | Contents of a map, used packs, missing textures |
| core | `replace` | Other textures in place of missing ones, and the choice of fitting ones, see [DEC-027](../decisions/027-replace-textures-in-memory.md) |
| core | `geometry` | Smoothing, strips, wall openings, floors, roofs, outlines of caves and materials, shore distances, visible area of lights, triangles; no GPU types |
| core | `scene` | Ordered drawing list of a level, missing textures and fonts, elements that cannot be drawn completely |
| render | `images` | Decode, size limits, smaller sizes, preparation for recolouring, placeholder |
| render | `fonts` | Find installed fonts, outlines of letters |
| render | `gpu` | Device, pipelines, shaders |
| render | `textures` | Textures on the graphics card, only as fine as needed, within the memory limit |
| render | `compose` | Light levels, put two of them, the grid, texts and a filter together |
| render | `renderer` | Draw a piece of a scene for an export, or the visible part for a window |
| render | `selection` | Frame around a part of the map that is being chosen |
| render | `marks` | Frames, handles and points of selected elements |
| render | `window` | Copy a finished picture into a window |
| render | `export` | Tiles, PNG and WebP files |
| app | `workspace` | What all windows share: device, packs, memory |
| app | `session` | One open map in one window, drawing thread |
| app | `editing` | Selection, pointer, undo |
| app | `placing` | Library, object at the pointer, drawing of paths and walls, snapping |
| app | `save` | Copy of the previous version |
| app | `settings` | Settings and the last view of each map, see [DEC-025](../decisions/025-settings-as-json-files.md) |
| app | `export_job` | One export of one or more levels in the background: progress, cancellation |
| app | `file_names` | Names of the images of several levels |
| app | `view` | Visible part of the map: zoom, pan, limits |
| ffi | `surface` | Window of the system as a drawing surface |

A command line tool in `macdraft-app` inspects maps and packs, see [REQ-012](../requirements/012-inspect-from-command-line.md).
It also exports images, see [REQ-013](../requirements/013-export-from-command-line.md).
It also measures the performance, see [REQ-016](../requirements/016-measure-performance.md).
The crate `macdraft-fixtures` builds synthetic maps and packs and is used by tests only.

## Data flow

1. The app opens a file.
   `map` reads it into a document and typed elements.
2. `library` resolves all texture paths.
   Unresolved ones become problems.
3. `scene` builds the drawing list for the chosen level.
4. The renderer draws the visible part, or tile by tile for an export.
   With light, a second level or a filter, each level gets a picture of its own, and these are put together at the end.
   For a blur, tiles are drawn with a margin.

The scene is immutable.
A change of level, packs or map creates a new one.
While something is being moved, states in between are skipped if building takes longer than the next one arrives.
Decoded images stay.
For windows it always contains the grid, which the renderer can hide.

## Interface to Swift

- Coarse-grained: open, describe, connect a window, change the view, choose a level and the one below it, list packs and missing textures, export.
  No single elements cross the boundary while drawing.
- For editing, Swift passes on the pointer and commands, and asks for a summary of the selection.
  Every command tells whether the map has changed, so that the document can register a step to take back.
- Swift owns the `CAMetalLayer` and passes its pointer and size.
  Rust draws into it.
  Swift keeps the layer until the window is disconnected.
- Rust reports changes with a message without content, on any thread.
  Swift then asks for the status on the main thread; many messages at once become one.
- Errors are typed.
  The app turns them into localised text.
  All texts exist in German and English.

## Threads

- Each window has its own drawing thread.
  Input only changes the view and wakes this thread, so it draws the newest view and skips the ones in between.
  The main thread never waits for decoding or export.
  It waits only when a window is disconnected, until the current picture is finished.
- Image decoding uses a worker pool.
  Until a texture is ready, the window shows the coarser one that is already loaded.
  Without one, terrain is a neutral area and other elements are left out.
- Packs are searched and scenes are built in the background.
- An export has its own thread, renderer and render target, and waits until all required textures are complete.
  It does not depend on the window.

## Memory

- Only the file table and metadata of packs are kept, see [DEC-006](../decisions/006-index-packs-lazily.md).
  Contents are read by position, see [DEC-014](../decisions/014-read-packs-by-position.md).
- Textures have a fixed budget, by default one quarter of the physical memory and at most 4 GB.
  All open windows share it equally.
  The least recently used are dropped first.
  If the visible ones do not fit together, all of them are loaded coarser.
- An export uses at most 2 GiB for textures.
  If the textures of a tile need more, it is drawn in several passes.
  Sizes larger than the output are not loaded.
- The pack index is kept in memory only, see [DEC-020](../decisions/020-no-stored-pack-index.md).

## File access

The user chooses pack folders and maps in system dialogs.
The app stores bookmarks with its settings, so folders are found again after they were renamed.
The app is not sandboxed.

## Build

Icons and the list of licences are generated by `make icons` and `make licenses` and are part of the repository.
A test fails if the list of licences is incomplete.

Cargo workspace, Swift package and a Makefile as the single entry point: core tests run on Linux and macOS, the app builds on macOS only, see [DEC-019](../decisions/019-swift-package-without-xcode-project.md).
Renderer tests run without a screen, on Linux with a software Vulkan driver.
With musl, threads have a stack too small for that driver; `.cargo/config.toml` enlarges it.
