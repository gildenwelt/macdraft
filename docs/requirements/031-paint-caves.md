# REQ-031 Paint caves

Caves are dug and filled, and their walls blasted open and closed, with a round brush, as in the original.

## Acceptance criteria

- The library has a ninth kind, Caves.
  It shows the cave textures of the packs, with Show, Search and Pack as for the other kinds.
  A click on a texture gives it to the cave of the shown level, as one step that can be taken back.
  macDraft brings no cave textures of its own ([DEC-004](../decisions/004-only-user-supplied-assets.md)); a cave with the texture of the original is shown as before.
- Below the textures are the size of the brush in five steps, the mode Dig or Blast Open, the ground colour, the wall colour and Show Blasted Areas.
  Size, mode and Show Blasted Areas are kept for the next time ([REQ-014](014-remember-settings.md)).
  Ground and wall colour are those of the cave of the shown level; a change applies to it at once, as one step.
- While the library shows Caves, the outline of the brush follows the pointer, and nothing is chosen ([REQ-030](030-the-library-chooses-only-its-kind.md)).
  Control and the mouse wheel change the size.
- Dragging with Dig makes cave, and with Option fills it again.
  Dragging with Blast Open opens the cave walls, and with Option closes them again.
  The stroke is shown while it is painted; from pressing to releasing it is one step that can be taken back exactly.
- A level without a cave gets one with the values of a new map at the first stroke.
  A cave whose bitmap cannot be read is not changed.
- The brush is as in the original:
  - Its five sizes are discs of 3, 4, 5, 6 and 11 cells for digging and of 3, 4, 5, 6 and 7 cells for blasting; a cell is 64 units.
  - The outline at the pointer has a radius of the size times 64 units.
  - While dragging, the brush paints again only when the pointer has moved at least 32 units.
  - The margin of the bitmaps stays empty.
- With Show Blasted Areas, the outlines of the areas blasted open are marked.
- After digging or filling, the walls of the buildings are cut anew where the cave lies, in the same step.
  Each piece keeps the texture, colour and corners of the walls of its building ([DEC-042](../decisions/042-cave-cuts-keep-the-look-of-building-walls.md)); a building without walls gets none.
  Doors and windows on pieces that are gone move to the nearest place on the walls, within 64 units ([REQ-029](029-draw-buildings.md)).

## Notes

- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.5.
