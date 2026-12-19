# REQ-027 Place and edit lights

Lights are placed from the library, chosen on the map and changed like objects.

## Acceptance criteria

- The library has a sixth kind, Lights.
  It always offers the three shapes Soft, Point and Fragments first, which macDraft draws itself, followed by the light textures of the packs.
  Search, pack, On this map, Recently used and Favorites work as for objects.
- A click on a shape or texture puts a light at the pointer; each click on the map places one, inside the map only.
  Escape or Stop Placing ends it.
- Before it is placed, range in cells (0.5 to 20, at first 5), intensity (0.5 to 3, at first 1), angle, Casts Shadows (at first on) and colour are chosen.
  The colours offered are the light palette of the map; the first of it is the first colour.
- Control and the mouse wheel change the range, Option and the wheel the angle.
- Snap to Grid works as for objects.
- While Lights is chosen in the library, the level is shown lit, whatever the Light switch says.
  Exports follow the Light switch.
- While the library or the selection is shown, every light of the level has a small circle in its middle and a thin ring for its range.
  These marks never appear in an export.
- A click on the middle of a light chooses it, above everything else.
  Frames, Shift-click, dragging, the arrow keys, copying, duplicating, mirroring, deleting and undo work as for objects.
  The handles turn the light; scaling changes its range.
- The selection shows range, intensity, angle, shadows, colour and position of a single light, and range, intensity, angle, shadows and colour shared by several.
  Other Texture… gives the chosen lights another shape or texture.
- A light whose texture is missing keeps it and is drawn as Soft ([REQ-011](011-report-unsupported-elements.md)).
- Placed and changed lights are written with the fields the original writes, and in its order.

## Notes

- The fields and the values of the original's light tool are in [map-format.md](../spec/map-format.md), section 5.11.
