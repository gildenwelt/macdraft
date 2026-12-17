# macDraft

macDraft is a native macOS application for battle maps.
It opens maps and asset packs in the formats of Dungeondraft, displays them and exports them as images.
Editing follows later.

**Status:** milestone M1.
Maps and packs can be read and inspected on the command line.
There is no display and no app yet, see the [roadmap](docs/spec/roadmap.md).

## Goals

- Keep existing `.dungeondraft_map` and `.dungeondraft_pack` files usable on macOS.
- Version 1: display maps faithfully, export PNG and WebP.
- Later versions: edit maps and save them so that the original program can still open them.

## Build

Rust 1.87 or later is required.

```
make build         # build everything
make test          # tests with synthetic data
make test-corpus MACDRAFT_CORPUS=<folder>   # tests with your own files in maps/ and packs/
target/release/macdraft map info <map> --packs <folder>
```

`make help` lists all targets.

## Structure

| Path | Content |
|---|---|
| `crates/macdraft-core/` | Map format, packs, reports |
| `crates/macdraft-app/` | Command line tool, later the interface to the app |
| `crates/macdraft-fixtures/` | Synthetic test data |
| `docs/spec/` | [Overview](docs/spec/overview.md), [architecture](docs/spec/architecture.md), [map format](docs/spec/map-format.md), [pack format](docs/spec/pack-format.md), [rendering](docs/spec/rendering.md), [roadmap](docs/spec/roadmap.md), [open questions](docs/spec/open-questions.md) |
| `docs/requirements/` | What the application must do |
| `docs/decisions/` | Why it is built this way |

## Legal

macDraft is an independent project, not affiliated with or endorsed by the makers of Dungeondraft.
Dungeondraft is a trademark of its owner and is named here only to describe compatibility.
macDraft contains no code, shaders or artwork of the original.
Users supply their own asset packs and are responsible for the licences of those packs.
