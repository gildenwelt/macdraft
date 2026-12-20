# REQ-029 Draw buildings

Floors of buildings are drawn with rectangles, ellipses and polygons; a building is chosen by a click, its corners are moved and its look is changed; floor cells and walls follow as in the original.

## Acceptance criteria

- The library has an eighth kind, Buildings.
  It shows the tilesets of the packs, simple, smart and double smart ones, with search, pack, On this map, Recently used and Favorites as for objects.
  macDraft brings no tilesets of its own ([DEC-004](../decisions/004-only-user-supplied-assets.md)).
- A click on a tileset starts drawing; Escape or Stop Placing ends it.
  The floor colour then becomes that of the tileset, or white.
- Before drawing, the shape (Rectangle, Ellipse or Polygon), the floor colour, the wall, the wall colour and Bevelled Corners (at first on) are chosen.
  Below the tilesets, the library shows the wall textures of the packs with filters of their own, Show, Search and Pack, and a button No Wall above them; a click there chooses the wall without leaving the kind Buildings.
  The other settings follow below both.
  These settings are kept for the next time ([REQ-014](014-remember-settings.md)); a shape that no longer exists is read as Rectangle.
- Rectangles and ellipses are dragged on the map, snapping to the grid like walls.
  While dragging, the shape is marked and its size in cells is shown next to the pointer.
  An ellipse has as many corners as in the original.
- A polygon is drawn point by point like a wall: a click on the first point, a double-click or Return finishes it, Delete removes the last point, Escape discards it.
- While Option is held, the shape is taken away from the floors instead of added.
- While the library shows Buildings, a click on a floor chooses its building, also before a tileset is chosen; a click into a hole does not.
  The outline and corners of the chosen building are marked.
  The library takes on its look: the tileset and colour of the cell that was clicked, and the texture, colour and corners of its walls, or No Wall.
  With Polygon, the click chooses a building only before the first point, and only one that is not chosen yet.
  A click beside the buildings, Escape, another kind or another level chooses none.
- Dragging a corner of the chosen building moves it; dragging an edge adds a corner there and moves it; Delete removes the corner under the pointer, and an outline with three corners disappears.
  The floor and walls follow with the look of the library, which is that of the building unless it was changed.
- While a building is chosen, every change of tileset, floor colour, wall, wall colour or corners in the library applies to it as one step:
  - Tileset and floor colour change the cells with floor that its outline reaches.
  - Wall, wall colour and corners change its generated walls; No Wall removes them, and a wall for a building without walls makes them as for a new floor.
  - The shape only changes what is drawn next.
- Dragging beside the corners of the chosen building draws a new shape as before.
- After each change, as in the original:
  - The floor cells that the change touches take the tileset and colour of the brush where an outline reaches them, and are emptied elsewhere.
  - Walls of the building follow the outlines, except inside the cave of the level.
  - A wall whose points stay the same is kept with everything it has.
  - A wall with as many points as before keeps its texture and colour; other new walls take those of the brush, but only where they touch the new shape.
  - Doors and windows of replaced walls move to the nearest place on the new walls, within 64 units.
- Every change is one step that can be taken back exactly.
- Manual walls, and everything else on the map, stay as they are.

## Notes

- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.1.
- Arcs in polygons, which the original draws with a key held, are not part of this requirement.
