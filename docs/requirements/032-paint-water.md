# REQ-032 Paint water

Water is painted with a round brush and drawn with rectangles, ellipses and polygons, as in the original, and a lake can be chosen to change its look.

## Acceptance criteria

- The library has a tenth kind, Water, without textures.
  Below it are the shape (brush, rectangle, ellipse or polygon), the size of the brush in five steps, the deep and the shallow colour, the width of the shore from 0.5 to 4 cells and Disable Border.
  Shape, size, colours and width are kept for the next time ([REQ-014](014-remember-settings.md)); at first they are those of the original.
  Disable Border belongs to the shown level and applies at once, as one step that can be taken back.
- While the library shows Water, nothing else is chosen ([REQ-030](030-the-library-chooses-only-its-kind.md)).
- The brush:
  - Its outline follows the pointer; Control and the mouse wheel change the size.
  - Dragging paints water, and with Option takes it away.
  - Its five sizes are discs of 3, 4, 5, 6 and 11 cells of 64 units; while dragging, it paints again only when the pointer has moved at least 32 units.
- Rectangles and ellipses are dragged, and snap to the grid like the floors of buildings; with Option they take water away.
  The size of the shape is shown next to the pointer.
- A polygon is drawn point by point, like the floor of a building: a double-click, Return or a click on its first point finishes it, Delete removes the last point, Escape discards it.
  With Option held when it is finished, it takes water away.
- What is painted or drawn is shown by lines while it is not finished.
  From pressing to releasing, or from the first point of a polygon to its end, it is one step that can be taken back exactly.
- As in the original, the new water is joined with all water of the level, or cut out of it, in whole map units.
  A lake that stays as it is keeps its look; a new or changed lake takes the look of the library.
  Areas, holes and islands in holes are written as a tree, with the fields the original writes.
- Lakes are chosen:
  - A click without Option on a lake chooses it, with a rectangle, an ellipse or the brush, and before the first point of a polygon; the brush paints nothing then.
  - Its outline is marked and the library takes on its colours and width.
  - A change of the colours or the width in the library changes the chosen lake, as one step.
  - A click beside the water, Escape, another kind, another level and every change of its outline choose no lake.
- Water that cannot be read is not changed.
- Older files keep one look for all lakes next to the tree; at the first change every lake gets the look it is shown with instead ([DEC-043](../decisions/043-lakes-are-matched-regardless-of-their-first-point.md)).

## Notes

- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.7.
