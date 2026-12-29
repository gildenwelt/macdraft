# REQ-034 Draw patterns

Pattern shapes are drawn as rectangles, ellipses and polygons, and a pattern is chosen by a click to change its look and its corners, as in the original.

## Acceptance criteria

- The library has a twelfth kind, Patterns, with the textures of the packs from patterns, colourable patterns and simple tilesets, with Show, Search and Pack.
  A button before them stands for a plain colour without a texture.
  A click on a texture chooses it for new patterns, and its colour becomes the usual one, as in the original: white for patterns, a red brown for colourable patterns, the colour of the tileset for simple tiles.
- Below the textures are the shape (Rectangle, Ellipse, Polygon), the colour, the rotation of the texture from −180° to 180°, Outline and the layer, with the same choice as for objects.
  At first the layer is User Layer 1 (100), as in the original.
  All of them are kept for the next time ([REQ-014](014-remember-settings.md)).
- Rectangles and ellipses are dragged, snap as for buildings, and show their size next to the pointer.
  Polygons are drawn point by point; a double-click, Return or a click on the first point finishes them.
- Each pattern is a new element with a new id, after the other patterns of its layer; the patterns of the level stay in the order of their layers.
  Option takes nothing away, as in the original.
- A polygon that crosses itself, or has no area, is not drawn: a message says why, and its points stay to be corrected.
- A click without dragging chooses the topmost pattern under the pointer that is not locked; for polygons this holds before the first point.
  Its outline and corners are marked, and the library takes on its texture, colour, rotation and outline.
  A change of these in the library changes the chosen pattern, as one step that can be taken back; the layer only applies to new patterns.
- Corners and edges of the chosen pattern can be dragged within 16 points, as in the original; dragging an edge adds a corner.
  Delete removes the corner under the pointer, and the whole pattern if it has three.
- A click beside it, Escape, another kind or another level lets go of the chosen pattern.
- Patterns that are turned, moved or scaled are found and changed correctly; their points stay in their own frame.
- While the library shows patterns, nothing else is chosen ([REQ-030](030-the-library-chooses-only-its-kind.md)).
- Choosing patterns with the other elements, moving, copying and changing them in the inspector is [REQ-035](035-patterns-as-elements.md).

## Notes

- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.2.
