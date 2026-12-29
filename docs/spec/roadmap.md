# Roadmap

A milestone is finished when its acceptance criteria are met.

## Version 1: display and export

### M1 Formats

Read maps and packs; command line tool for inspection: REQ-012.

- All maps of the local corpus open without error, and writing them back in memory yields the same JSON content.
- All packs of the corpus are indexed.
  Damaged archives give an error, never a crash (randomised tests).
- The tool lists levels, element counts, used packs and missing textures.

### M2 Renderer

Terrain, floors, objects, paths, walls, portals, patterns, roofs, grid, shadows, recolouring; export on the command line: REQ-013.

- Reference images show no relevant difference side by side.
  Measured differences and their causes are documented.
- Tile borders are invisible: tiled and untiled rendering differ only by rounding.

### M3 macOS app

REQ-001 to REQ-005, REQ-007 (grid), REQ-008, REQ-009, REQ-011.
First usable version.

- A real map with several hundred objects opens in under three seconds after the packs have been read.
- Zooming and panning run at 60 frames per second on an Apple M1.

It is built in two steps:

- **M3a Viewer:** open maps, choose pack folders, zoom and pan, grid, switch levels, number of missing textures and of elements not displayed.
- **M3b Export and packs:** export dialog, pack list with search and conflicts, places of missing textures, notice before an export, watching the folders.

### M4 Complete display

Edges of smart floors, caves, materials, water, lights, texts, several levels: REQ-006, rest of REQ-007, REQ-010.
Also: remembered settings (REQ-014), export of several levels (REQ-015), measuring (REQ-016), replacing missing textures in the view (REQ-017), app icon, list of licences.
With it all functions planned for version 1 exist.
Releases: 0.1.0 after M5, 0.2.0 after M6.

- Each element type is covered by tests with synthetic maps.
  The comparison with reference images is open, because none are available, see [open questions](open-questions.md).
- REQ-011 reports nothing for maps of the corpus.

## Version 2: editing

### M5 Edit and save

Selection, objects, paths, walls, portals, terrain, undo, backups, writing replaced textures into the map.

It is built in steps:

- **M5a Objects:** select, change, undo, save with a backup, write replaced textures into the map: REQ-018, REQ-019, rest of REQ-017.
- **M5b New objects:** library, placing, colours, snapping: REQ-020, REQ-021.
- **M5c Paths and walls:** select, change, edit points, draw: REQ-022, REQ-023.
- **M5d Doors and windows:** place, choose, move, change: REQ-024.
- **M5e Terrain:** paint, fill, slots and switches: REQ-025.
- **M5f New maps:** size with templates, shadows and wear, terrain for the whole map: REQ-026.

Criteria for all steps:

- A map saved by macDraft opens in the original program and looks the same.
- An unchanged map is identical in content after saving.

## Version 3: remaining tools

### M6

Buildings, caves, water, materials, patterns, lights, roofs, texts, scatter, prefabs, tags, trace image, map size, Universal VTT, JPEG, pack creation, map wizard.

It is built in steps:

- **M6a Lights:** place from the library, choose, move, change, marks, lit while placing: REQ-027.
- **M6b Texts:** write on the map, choose, move, change font, size, colour and box: REQ-028.
- **M6c Buildings:** draw floors as rectangles, ellipses and polygons, take them away, choose a building by a click, move its corners and change its look; floor cells and walls follow: REQ-029.
  While the library is open, only elements of its kind are chosen: REQ-030.
- **M6d Caves:** dig and fill caves, blast their walls open and close them, change their texture and colours; building walls follow: REQ-031.
- **M6e Water:** paint water with the brush and with shapes, take it away, choose a lake and change its look, turn the border off: REQ-032.
- **M6f Materials:** paint materials into a layer and erase them, make them smooth: REQ-033.
- **M6g Patterns:** draw patterns as rectangles, ellipses and polygons, choose one by a click, change its look and corners: REQ-034.
- **M6h Patterns as elements:** choose patterns with the other elements, move, turn, mirror, copy, reorder and delete them, change them in the inspector: REQ-035.
- **M6i Roofs:** draw roofs as boxes and along ridges, change their shading per level, choose and change them with the other elements: REQ-036.
- **M6j Scatter:** scatter several objects in one stroke with random angle, size and colour: REQ-037.
- **M6k Prefabs:** make prefabs of chosen elements, place them as groups, choose groups together and separate them: REQ-038.
- **M6l Tags:** filter objects by several tags and by tag sets, keep own tags in place of those of the packs, import and export them: REQ-039.
- **M6m Trace image:** lay a picture over the map, move, scale, fade and hide it, never export it: REQ-040.
- **M6n Map size:** add or take away cells on every side, with elements and grids moving along: REQ-041.
- **M6o Universal VTT:** export levels as `.dd2vtt` files with walls, doors and lights, PNG or WebP inside: REQ-042.
- **M6p JPEG:** export images as JPEG with a quality, also inside Universal VTT files: REQ-043.
- **M6q Map wizard:** roll a dungeon or a cave for a level, from the New dialog or the menu: REQ-044.
- **M6r Create asset packs:** build packs from folders of raw assets, with thumbnails and the id kept, also from the command line: REQ-045.
- **M6s Map settings and levels:** grid style and colour, wear, ambient light, and levels added, copied, renamed, ordered and deleted: REQ-046.
- **M7a Tools in the toolbar:** one button shows and hides the sidebar, and the tools that choose its content sit next to it: REQ-047.

## Feature coverage

| Feature of the original | Milestone |
|---|---|
| Open, recent maps, asset selection | M3 |
| Zoom, pan, grid toggle | M3 |
| PNG and WebP export, PPI presets, crop | M3 |
| Lighting toggle, level switch, compare levels | M4 |
| Export overlay, brightness, focus, camera filter | M4 |
| New map, save, save as, automatic backups, undo and redo | M5 |
| Select, move, rotate, scale, mirror, copy, delete, layer change | M5 |
| Object tool with library, search and colours | M5 |
| Path, wall and portal tool, edit points, snap | M5 |
| Terrain brush, fill, biomes | M5 |
| Building, cave, pattern, water, material, roof, text and light tool | M6 |
| Scatter tool, prefabs, tags and tag sets | M6 |
| Environment, map and level settings, grid style | M6 |
| Trace image, change map size, map wizard | M6 |
| JPEG and Universal VTT export | M6 |
| Create asset packs | M6 |
| Mods | not planned |
| Update check through the original vendor | not planned |
