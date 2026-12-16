# Overview

## Vision

Maps made with Dungeondraft stay usable on macOS, with the asset packs their owners already have.
macDraft is first a faithful viewer and exporter, then an editor.

## Scope

| Version | Content |
|---|---|
| 1 | Open maps, manage packs, display all element types, export PNG and WebP |
| 2 | Edit and save: objects, paths, walls, portals, terrain |
| 3 | Remaining tools, Universal VTT export, pack creation |

The steps are described in the [roadmap](roadmap.md).

## Non-goals

- Mods written for the original program.
  Their data in map files is preserved.
- Windows, Linux or iOS user interfaces.
- Delivering or importing artwork of the original program.
- Pixel-identical output.
  The goal is that a user sees no relevant difference side by side.

## Quality goals

1. **Fidelity:** existing maps look as their author expects.
2. **Safety:** no user file is damaged.
   Missing content is visible.
3. **Scale:** large maps and pack collections of many gigabytes work on a normal Mac.
4. **Native feel:** standard macOS windows, menus, shortcuts and gestures.

## Glossary

| Term | Meaning |
|---|---|
| Cell | One grid square, 256 units |
| Unit | Map coordinate, one pixel at 256 PPI |
| PPI | Exported pixels per cell |
| Level | A storey of the map |
| Layer | Numbered drawing height within a level |
| Pack | Archive with textures and metadata |
| Portal | Door, window or opening |
| Wear | Texture that makes floors and walls look used |
| Tileset | Image with several floor tiles |
