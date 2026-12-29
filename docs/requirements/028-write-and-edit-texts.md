# REQ-028 Write and edit texts

Texts are written directly on the map, chosen and changed like objects.

## Acceptance criteria

- The library has a seventh kind, Texts.
  Instead of textures it shows the settings for new texts: font, font size, colour, Text Box with shape, border width, background and border colour.
- The fonts offered are those of the map first, then those installed on the Mac.
  Only fonts that macOS reports as active are offered, one entry per family; the styles of a family with several are in a submenu.
  At first the font is the one used last, or Libre Baskerville as in the original.
- Sizes go from 8 to 256 in whole numbers, at first 32; border widths go from 0 to 16, at first 4.
  The first colours are black for the font, white for the background and black for the border, as in the original.
- All settings for new texts are kept for the next time ([REQ-014](014-remember-settings.md)).
- While Texts is chosen, a click beside all texts gives up the selection and opens a field for typing at that place.
  Return or a click beside the field puts the text into the map as one step; Escape or a field without text writes nothing.
- While Texts is chosen, a click on a text chooses it and dragging moves it, as in the original; Shift-click adds to the selection.
- While Texts is chosen and only texts are chosen, the library shows their font, size, colour and box.
  A change there applies to them as one step and to the next new texts as well, as in the original.
- A text is a single line, as in the original.
- A double-click on a text opens the field with its line at its place; the map hides the text meanwhile.
- A click on a text chooses it, above everything else.
  Frames, Shift-click, dragging, the arrow keys, copying, duplicating, deleting and undo work as for objects.
- Texts are neither turned, scaled nor mirrored; when only texts are chosen there are no handles, and they do not snap to the grid.
- The selection shows line, font, size, colour and box of the chosen texts, also of several at once.
- A font that is not installed is replaced and reported as before ([DEC-023](../decisions/023-fonts-of-the-system.md)); its name stays in the map.
- New and changed texts are written with the fields the original writes, and in its order.

## Notes

- The fields and the values of the original's text tool are in [map-format.md](../spec/map-format.md), section 5.13.
