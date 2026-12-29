# Changelog

Versions follow [Semantic Versioning](https://semver.org).
Before 1.0.0 everything may change.

## 0.1.0 (not released)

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
- Save maps, with a copy of the previous version next to them.
- Write replaced textures into the map.
- Settings and the view of each map are kept in `~/.config/macdraft`.
- Measure the performance, in the app and on the command line.
- macDraft is under the Anti-Capitalist Software License 1.4.
- Command line tool to inspect maps and packs and to export maps.

### Known limits

- Only objects, paths and walls can be edited, and new maps cannot be created yet.
- Built-in textures of the original appear as placeholders.
- Caves, water, materials, lights and texts have not been compared with the original.
