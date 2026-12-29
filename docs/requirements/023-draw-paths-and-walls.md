# REQ-023 Draw paths and walls

New paths and walls are drawn point by point.

## Acceptance criteria

- The library ([REQ-020](020-insert-objects.md)) switches between objects, paths and walls.
  Search, pack, textures of this map, recently used ones and favourites apply to the chosen kind; tags exist for objects only.
- After a click on a texture each click on the map adds a point.
  The line up to the pointer is shown half transparent.
- A double click or Return finishes the line.
  A click on the first point closes and finishes it, from three points on.
- Delete removes the last point.
  Escape discards the line, another Escape puts the texture away.
- Points snap to the grid ([REQ-021](021-snap-to-grid.md)) and may lie outside of the map.
- The properties of [REQ-022](022-edit-paths-and-walls.md) are chosen beforehand and stay for the next line.
  Control and the mouse wheel change the width of a path.
- A new path is as wide as its texture is high, unless another width is chosen.
  It is fully smoothed and on layer 100.
- A new wall is white with beveled corners; its shadow starts with the default of the map.
- Every finished line is one step to take back.
- New paths and walls have the same fields as those of the original, and an id of their own.
  Their pack is added to the list of the map if it is not there yet.
- An unfinished line is neither saved nor exported.

Not included: drawing freehand.

Milestone: M5
