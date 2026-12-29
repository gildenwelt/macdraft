# REQ-033 Paint materials

Materials are painted into a layer of a level with a round brush, and erased again, as in the original.

## Acceptance criteria

- The library has an eleventh kind, Materials, with the material textures of the packs, with Show, Search and Pack.
  A click on a texture chooses the material to paint; Stop Placing ends painting.
  Textures of materials that the chosen layer of the shown level has are marked.
- Below the textures are the size of the brush in five steps, the layer, with the same choice as for objects, and Smooth.
  Size and layer are kept for the next time ([REQ-014](014-remember-settings.md)); at first the layer is Below Ground (-400), as in the original.
  If the layer has the chosen material, Smooth shows its value, and a change applies to it at once, as one step that can be taken back.
  Otherwise Smooth applies to the material when it is first painted into the layer; it is kept as well.
- While the library shows Materials and a material is chosen, the outline of the brush follows the pointer, and nothing is chosen ([REQ-030](030-the-library-chooses-only-its-kind.md)).
  Control and the mouse wheel change the size.
- Dragging paints the material into the layer, and with Option erases it; other materials stay as they are.
  The stroke is shown while it is painted; from pressing to releasing it is one step that can be taken back exactly.
- The brush is as in the original:
  - Its five sizes are discs of 3, 4, 5, 6 and 7 cells of 128 units.
  - The outline at the pointer has a radius of the size plus one, times 128 units.
  - While dragging, the brush paints again only when the pointer has moved at least 32 units.
  - The margin of the bitmap stays empty.
- A material the layer does not have yet is added at the end of its list, and a new layer at the end of the materials of the level.
  A material that is erased completely is removed from its list; the layer stays, empty.
- A material whose bitmap cannot be read is not changed, nor are materials that cannot be read at all.

## Notes

- The original can move a material to the front of its layer, but does not save that: after opening the file the order of the file holds again.
  macDraft does not offer it.
- How the fields are written is in [map-format.md](../spec/map-format.md), section 5.8.
