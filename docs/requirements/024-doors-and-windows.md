# REQ-024 Doors and windows

Doors, windows and openings are placed in walls, moved, changed and deleted.

## Acceptance criteria

- The library ([REQ-020](020-insert-objects.md)) has doors as a fourth kind, with search, pack, textures of this map, recently used ones and favourites.
  Above them it offers an opening without a door.
- After a click on a door it appears half transparent on the wall at the pointer, as soon as the pointer is at most 16 points away from a wall.
  This holds for walls of buildings as well, not for the edges of caves.
  Where it may not be, it does not appear: across a bend of the wall, beyond the end of an open wall, or overlapping another door of the same wall.
  A click places it, Escape puts it away.
- The opening is as wide as the image of the door, 256 units without an image.
  The width of an opening can be chosen.
- With snapping ([REQ-021](021-snap-to-grid.md)) a door moves along its wall in whole and half cells, and to a point of the wall within 16 units where the wall goes on straight.
- Whether a door blocks light and whether it is turned around are chosen beforehand, and can be changed for a chosen door.
  F turns it around.
- A click on a door chooses it, before its wall.
  A door is chosen on its own: Shift, ⌘A and frames choose paths, objects and walls only.
  The list next to the map shows its image, whether it blocks light, whether it is turned around, and the width of an opening.
- Dragging a door moves it to the nearest allowed place at the pointer, on its own wall or on another one.
  Where there is none, it stays where it was.
  The arrow keys move it along its wall.
- Delete removes the chosen door.
  Another image can be chosen; the opening takes its width if there is room.
- Every change is one step to take back, byte by byte.
- New doors have the same fields as those of the original and an id of their own.
  Their pack is added to the list of the map if it is not there yet.
- A door at the pointer or being dragged is neither saved nor exported.

Not included: free-standing doors, choosing several doors at once.

Milestone: M5
