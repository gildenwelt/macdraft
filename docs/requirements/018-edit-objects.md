# REQ-018 Select and edit objects

Objects can be selected on the map, changed, and every change can be taken back.

## Acceptance criteria

- A click selects the topmost object whose visible shape is hit, not only its rectangle.
  With Shift it is added to the selection or removed from it.
- Dragging from an empty place selects all objects that lie completely in the frame.
  ⌘A selects all objects of the level, Escape none.
- Selected objects are moved with the pointer or with the arrow keys, by an eighth of a cell or, with Shift, by a whole one.
- The handles around the selection turn and scale it.
  With Shift it turns in steps of 15 degrees.
  The ratio of the sides stays.
- The picture follows the pointer.
  Escape while dragging brings everything back.
- M mirrors, ⌘D duplicates, Delete removes.
  Copies get ids of their own.
- A list next to the map shows and changes position, angle, size, layer, order within the layer, shadow and colour.
  Angle and size have small arrows that change them by 5.
- ⌘Z and ⇧⌘Z take back and repeat up to 500 steps.
  Two buttons left of the choice of the level do the same and are dimmed when there is nothing to take back or repeat.
  Afterwards the map is the same as before, byte by byte.
- Locked objects cannot be selected.
  Objects with a missing texture can.
- While a part of the map is being chosen for an export, nothing can be edited.
- Frames and handles never appear in an export.

Snapping is described in [REQ-021](021-snap-to-grid.md), paths and walls in [REQ-022](022-edit-paths-and-walls.md).

Not included yet: changing the ratio of the sides, and other elements than objects, paths and walls.

Milestone: M5
