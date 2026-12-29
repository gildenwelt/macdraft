# Changelog

Versions follow [Semantic Versioning](https://semver.org).
Before 1.0.0 everything may change.

## 0.3.0 (not released)

### Changed

- One toolbar button shows and hides the sidebar; next to it are the tools, the selection tool first, then the kinds of the library.
- The View menu has Sidebar and Selection Tool in place of Library and Show Selection.

## 0.2.0 (not released)

### Added

- Place lights from the library, and change their colour, intensity, range and shadows.
- Write texts on the map, and change their font, size, colour and box.
- Draw buildings as rectangles, ellipses and polygons, take parts away, and move their corners; floors and walls follow.
- Dig and fill caves, open and close their walls, and change their texture and colours.
- Paint water with the brush and with shapes, and change the look of a lake.
- Paint materials into layers, erase them and make them smooth.
- Draw patterns, and choose, move, turn, mirror, copy, reorder and delete them like other elements.
- Draw roofs as boxes and along ridges, with shading per level.
- Scatter several objects in one stroke with random angle, size and colour.
- Make prefabs of chosen elements and place them as groups.
- Filter objects by several tags and by tag sets, keep own tags, import and export them.
- Lay a trace image over the map; it is never exported.
- Add or take away cells on every side of a map.
- Export levels as Universal VTT files with walls, doors and lights.
- Export images as JPEG with a quality, also inside Universal VTT files.
- Roll a dungeon or a cave for a level with the map wizard, also for a new map.
- Build asset packs from folders, with thumbnails, also on the command line with `macdraft pack create`.
- Change the grid style and colour, the wear and the ambient light, and add, copy, rename, order and delete levels.
- While the library is open, only elements of its kind are chosen.

### Changed

- The new Map menu holds Tags, Asset Packs, Create Asset Pack, Change Map Size, Map Wizard and Map Settings.

### Known limits

- Built-in textures of the original appear as placeholders.
- Smart floor edges, caves, water, materials, patterns, lights and texts follow analysed behaviour and have not been compared with reference images of the original.
- Mods are not supported.
- macDraft runs on Apple silicon with macOS 14 or later.

## 0.1.0 (2026-12-19)

### Added

- Open maps and display them with terrain, caves, floors, water, patterns, materials, paths, objects, portals, walls, roofs, lights, texts and grid.
- Show another level below the current one, with brightness, blur and opacity.
- Camera filters, light and grid can be switched.
- Export as PNG and WebP, also a part of the map that is chosen with the pointer, and several levels at once.
- Manage asset packs, list missing textures and fonts with their places on the map.
- Choose other textures from the packs for missing ones, with the result visible on the map at once.
- Select objects and move, turn, scale, mirror, duplicate, delete and reorder them, with undo.
- Find objects in the packs by words, pack and tag, keep favourites, and place them on the map.
- Recolour objects, and snap them to the grid.
- Select and change paths and walls, also their points; doors and windows follow their wall.
- Draw new paths and walls point by point.
- Place doors, windows and openings in walls, and move and change them.
- Paint, fill and switch terrain.
- Create new maps with a chosen size, shadows, wear and terrain.
- Save maps, with a copy of the previous version next to them.
- Write replaced textures into the map.
- Settings and the view of each map are kept in `~/.config/macdraft`.
- Measure the performance, in the app and on the command line.
- macDraft is under the Anti-Capitalist Software License 1.4.
- Command line tool to inspect maps and packs and to export maps.

### Known limits

- Only objects, paths, walls, doors, windows and terrain can be edited.
- Built-in textures of the original appear as placeholders.
- Caves, water, materials, lights and texts have not been compared with the original.
