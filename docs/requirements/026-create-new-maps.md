# REQ-026 Create new maps

A new, empty map is made with a chosen size and opened as an untitled document.

## Acceptance criteria

- File › New… (⌘N) opens the window New Map.
- The size is given in cells, 1 to 500 in each direction.
  Templates offer 35 × 20, 48 × 27, 11 × 8 and 16 × 11, and the user's own sizes.
- Save as Template… keeps the current size under a name; Remove Template removes one of the user's own templates.
  The four fixed templates cannot be removed.
- Wall Shadows, Object Shadows and Building Wear are switched for the whole map, all on at first.
- A terrain texture from the packs may cover the whole map in brush 1.
  Without one, brush 1 names the first terrain texture of the original, as in a new map of the original.
- All choices, the templates included, are kept for the next time ([REQ-014](014-remember-settings.md)).
- Create opens the map with one level Ground.
  Nothing is written until the map is saved; the first save asks for name and place and makes no backup copy, as there is no previous file.
- The new map has the fields that the original writes into a new map and reads without any problem.
  It lists only the packs of the textures it uses.
- When the app starts it still offers to open a map.

## Notes

- The fields of a new map are described in [map-format.md](../spec/map-format.md), section 9.
