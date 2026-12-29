# REQ-020 Find and insert objects

Objects from the packs can be found and placed on the map.

## Acceptance criteria

- A library next to the map shows all objects with a picture; O shows and hides the sidebar with it.
  Its kinds are chosen by the tools in the toolbar ([REQ-047](047-tools-in-the-toolbar.md)), each with its name as tooltip; the name of the shown kind is written at the top of the library.
- They are found by words from name, folder or pack, by pack and by tag.
  All conditions apply together.
- Instead of all objects the library shows those of this map with frequent ones first, the 100 of each kind placed last, or favourites.
  If such an object is in no known pack, the library tells how many are not available.
- After a click on an object it appears half transparent at the pointer.
  Each click on the map places one, until Escape.
  Outside of the map nothing is placed.
- Angle, size, mirroring, layer, shadow and colour are chosen beforehand and stay until they are changed.
  The comma and full stop keys turn by 15 degrees, M mirrors.
  The mouse wheel scales with Control and turns with Option, by about 5 percent and by 5 degrees for each notch.
  Small arrows beside angle and size change them by 5.
- The shadow starts with the default of the map.
- Only objects that can be recoloured have a colour.
  It comes from the palette of the map or is chosen freely, and it can be changed later for selected objects.
- Every placed object is one step to take back.
- New objects have the same fields as those of the original, and an id of their own.
  Their pack is added to the list of the map if it is not there yet.
- The map can be moved and zoomed while placing, with the wheel alone and with Command.
- The object at the pointer is neither saved nor exported.

Paths and walls are described in [REQ-023](023-draw-paths-and-walls.md).

Not included yet: scattering several objects, random choice, changing the palette.

Milestone: M5
