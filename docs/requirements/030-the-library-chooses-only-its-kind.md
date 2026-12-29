# REQ-030 The library chooses only its kind

While the library is open, the pointer chooses only elements of the kind it shows, as in the original.

## Acceptance criteria

- With the library open, a click, a frame, Select All and a double-click choose only elements of the kind shown:
  Objects choose objects, Paths paths, Walls walls, Doors doors, windows and openings, Lights lights and Texts texts.
  With Buildings, a click chooses a building ([REQ-029](029-draw-buildings.md)) and nothing else; with Terrain nothing is chosen.
- An element of another kind above the pointer does not hide one of the kind shown below it.
- When the library opens or shows another kind, chosen elements of other kinds are no longer chosen.
- With the Selection tool ([REQ-047](047-tools-in-the-toolbar.md)) or no sidebar, everything that can be chosen is chosen as before ([REQ-018](018-edit-objects.md)).
- Elements of another kind that are added or pasted while the library is open are not chosen afterwards.
