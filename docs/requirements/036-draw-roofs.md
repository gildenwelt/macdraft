# REQ-036 Draw roofs

Roofs are drawn with the library, their shading is changed per level, and once drawn they are chosen and changed like the other elements.

## Acceptance criteria

- The library has the kind Roofs; it shows the roof styles of the packs, by their `tiles` file.
  A click on a style chooses it for new roofs; without a style nothing is drawn.
- In the mode Box, dragging on the map draws a roof over the box.
  Its ridge runs through the middle along the longer side, from the side where dragging began, which is the open end of a dormer; its width is half the shorter side.
  The size of the box is shown next to the pointer.
- In the mode Ridge, each click adds a point of the ridge; double-click or Return finishes the roof, Delete takes the last point back.
  The width is set in the library, 3 cells at first, from 0.1 to 16.
  The eave of the roof being drawn is shown.
- Sorting Over puts a new roof above the other roofs of the level, Under below them.
- Type is Gable, Hip or Dormer.
- Mode, sorting, type, width and style are kept in the settings (REQ-014).
- While the library shows roofs, nothing is chosen (REQ-030).
- The library shows the shading of the shown level: Shade, Sun Direction from −180 to 180 degrees and Contrast from 0 to 1.
  A change applies to all roofs of the level at once.
  Letting go of a slider is one step that can be taken back.
- Without a kind in the library, a click inside a roof chooses it, and a frame chooses roofs that lie completely inside it.
  Roofs are moved, turned, scaled, mirrored, copied and deleted like other elements.
- The inspector shows for chosen roofs the type and the width; when only roofs are chosen, Other Texture… offers the roof styles.
  A single roof shows its column, row and angle.
- Every change is one step that can be taken back.
  Fields that macDraft does not know survive.

## Notes

- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.12.
- Arcs in the ridge, and finishing a ridge with a right click, come later; the right mouse button moves the map in macDraft.
