# macDraft

macDraft is a native macOS application for battle maps.
It opens maps and asset packs in the formats of Dungeondraft, displays them and exports them as images.
Editing follows later.

**Status:** milestone M3a, a first viewer for macOS.
The app opens maps, zooms, pans, shows the grid and switches levels.
On the command line, maps and packs can be inspected and maps exported as PNG and WebP.
Caves, materials, water, lights and texts are not drawn yet; the export lists what is missing.
The app has no export yet, see the [roadmap](docs/spec/roadmap.md).

## Goals

- Keep existing `.dungeondraft_map` and `.dungeondraft_pack` files usable on macOS.
- Version 1: display maps faithfully, export PNG and WebP.
- Later versions: edit maps and save them so that the original program can still open them.

## Build

Rust 1.87 or later and a C compiler are required.
On Linux, export and renderer tests need a Vulkan driver; the software driver of Mesa is enough.

```
make build         # build everything
make test          # tests with synthetic data
make test-corpus MACDRAFT_CORPUS=<folder>   # tests with your own files in maps/ and packs/
target/release/macdraft map info <map> --packs <folder>
target/release/macdraft map export <map> --packs <folder> -o <image.png>
```

The app needs a Mac with Apple silicon, macOS 14 and Xcode:

```
make app           # build dist/macDraft.app
make run           # build and start it
```

To work on the app in Xcode, run `make framework` once and open `platforms/macos/Package.swift`.

`make help` lists all targets.

## Structure

| Path | Content |
|---|---|
| `crates/macdraft-core/` | Map format, packs, reports, geometry, scene |
| `crates/macdraft-render/` | Renderer and image export |
| `crates/macdraft-app/` | Sessions for the app, command line tool |
| `crates/macdraft-ffi/` | Interface between Rust and Swift |
| `crates/macdraft-fixtures/` | Synthetic test data |
| `platforms/macos/` | The macOS app |
| `docs/spec/` | [Overview](docs/spec/overview.md), [architecture](docs/spec/architecture.md), [map format](docs/spec/map-format.md), [pack format](docs/spec/pack-format.md), [rendering](docs/spec/rendering.md), [roadmap](docs/spec/roadmap.md), [open questions](docs/spec/open-questions.md) |
| `docs/requirements/` | What the application must do |
| `docs/decisions/` | Why it is built this way |

## Legal

macDraft is an independent project, not affiliated with or endorsed by the makers of Dungeondraft.
Dungeondraft is a trademark of its owner and is named here only to describe compatibility.
macDraft contains no code, shaders or artwork of the original.
Users supply their own asset packs and are responsible for the licences of those packs.
