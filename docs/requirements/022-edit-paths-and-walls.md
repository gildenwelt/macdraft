# REQ-022 Edit paths and walls

Paths and walls can be selected and changed like objects ([REQ-018](018-edit-objects.md)), and their points can be moved.

## Acceptance criteria

- A click selects what is on top at this place, no matter of which kind.
  A path is hit on its visible width, a wall on the height of its texture.
- Frames, Shift, ⌘A, moving, turning, scaling, mirroring, duplicating, deleting and the order within the layer work for mixed selections.
- Dragging from a path or wall that is not selected opens a frame instead of moving it, because paths are often wide and lie below everything else.
- A double click shows the points of a path or wall.
  They are moved with the pointer or the arrow keys, and they snap like objects ([REQ-021](021-snap-to-grid.md)).
  A double click on the line adds a point, Delete removes the chosen one, Escape hides the points.
- At least two points stay, three if the line is closed.
- Paths have texture, width, smoothness, layer, fading and narrowing at both ends, and can be closed.
  Walls have texture, colour, corners and shadow, and can be closed.
- Doors and windows go with their wall.
  They keep their size and their share of the segment, and follow its direction.
  If a segment goes away, they move to the nearest place on the wall.
  None is lost, unless the whole wall is deleted.
- Walls of buildings only change their texture, colour, corners and shadow, see [DEC-034](../decisions/034-keep-shape-of-building-walls.md).
  Everything else leaves them out, and the list next to the map says so.
- Every change can be taken back, byte by byte.

Not included yet: the shape of buildings.
Placing and moving doors is described in [REQ-024](024-doors-and-windows.md).

Milestone: M5
