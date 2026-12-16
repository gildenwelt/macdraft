# macDraft

macDraft is a native macOS application for battle maps.
It opens maps and asset packs in the formats of Dungeondraft, displays them and exports them as images.
Editing follows later.

**Status:** specification.
There is no code yet.

## Goals

- Keep existing `.dungeondraft_map` and `.dungeondraft_pack` files usable on macOS.
- Version 1: display maps faithfully, export PNG and WebP.
- Later versions: edit maps and save them so that the original program can still open them.

## Structure

| Path | Content |
|---|---|
| `docs/spec/` | [Overview](docs/spec/overview.md), [architecture](docs/spec/architecture.md), [map format](docs/spec/map-format.md), [pack format](docs/spec/pack-format.md), [rendering](docs/spec/rendering.md), [roadmap](docs/spec/roadmap.md), [open questions](docs/spec/open-questions.md) |
| `docs/requirements/` | What the application must do |
| `docs/decisions/` | Why it is built this way |

## Legal

macDraft is an independent project, not affiliated with or endorsed by the makers of Dungeondraft.
Dungeondraft is a trademark of its owner and is named here only to describe compatibility.
macDraft contains no code, shaders or artwork of the original.
Users supply their own asset packs and are responsible for the licences of those packs.
